//! Scoped Family lineage pane, active-chain ordering, and delayed hover-preview card.

use std::collections::BTreeSet;
use std::time::Duration;

use curvebook_doc::{ConstantValue, InfoSheet, LayoutItem, ProjectDocument, ResultStatus, SheetId, SheetSection};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconPalette, IconWeight, paint_icon_at, paint_icon_with_palette};
use crate::egui_shell::ui_kit::{TooltipSpec, show_domain_tooltip, show_tooltip, show_tooltip_for_control};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, doc_sheet_title};
use crate::inspect::ZLayer;
use crate::tr;
use crate::workspace_nav::{FamilyPaneNode, FamilyRelation};

use super::section_headers::draw_disclosure_triangle;
use super::state::{FamilyHoverPreviewInput, NavFrameSignals};
use super::tree_rows::{NavIconTone, allocate_visible_slot, paint_nav_sheet_icon};
use super::{LeadingDockContext, LeadingDockEguiState, LeadingDockFrameReport};

/// Estimate the natural scroll-area content height of `app.nav.family_nodes`.
fn estimate_family_scroll_content_height(app: &UiApp, tokens: &Tokens) -> f32 {
    let m = tokens.metrics;
    let row_gap = m.space_xxs;
    let single_row_h = m.min_hit_target_pt;
    let two_line_row_h = m.min_hit_target_pt + m.space_lg;
    let group_heading_h = m.font_ui_small_pt + m.space_xs;
    let anchor_div_h = m.space_xs + m.stroke_thin_pt;

    let mut anchor_count = 0usize;
    let mut upstream_count = 0usize;
    let mut downstream_count = 0usize;
    let mut rows_h = 0.0_f32;
    for node in &app.nav.family_nodes {
        rows_h += if node.has_duplicate_title && node.subtitle.is_some() { two_line_row_h } else { single_row_h };
        match node.relation {
            FamilyRelation::Anchor => anchor_count += 1,
            FamilyRelation::Upstream => upstream_count += 1,
            FamilyRelation::Downstream => downstream_count += 1,
        }
    }
    let group_count = usize::from(anchor_count > 0) + usize::from(upstream_count > 0) + usize::from(downstream_count > 0);
    let show_group_headers = group_count > 1;
    let mut extra_h = 0.0_f32;
    let mut item_count = app.nav.family_nodes.len();
    if anchor_count > 0 && (upstream_count > 0 || downstream_count > 0) {
        extra_h += anchor_div_h;
        item_count += 1;
    }
    if show_group_headers && upstream_count > 0 {
        extra_h += group_heading_h;
        item_count += 1;
    }
    if show_group_headers && downstream_count > 0 {
        if upstream_count > 0 {
            extra_h += m.space_xs;
        }
        extra_h += group_heading_h;
        item_count += 1;
    }
    let gaps_h = (item_count as f32) * row_gap;
    // Clean `6 pt` bottom breathing padding (`space_xs` space + `space_xxs` trailing cushion)
    // so the last Family row never sits flush/clipped against the status footer divider.
    let bottom_pad = m.space_xs + m.space_xxs;
    (rows_h + extra_h + gaps_h + bottom_pad).ceil()
}

/// Estimate the natural content height of the expanded `Family` sub-pane so the Leading Dock
/// auto-split fits all linked sheets cleanly when vertical space allows and stays compact (`~54–60 pt`)
/// on standalone single-sheet projects (`R10.65`, `R31.9`).
#[must_use]
pub(super) fn estimate_family_needed_height(app: &UiApp, tokens: &Tokens) -> f32 {
    let m = tokens.metrics;
    let chrome_h = m.stroke_thin_pt + m.min_hit_target_pt + m.space_xxs;
    if app.nav.family_nodes.is_empty() {
        return chrome_h + m.line_height_ui_small_pt + m.space_lg;
    }
    (chrome_h + estimate_family_scroll_content_height(app, tokens)).ceil()
}

fn render_family_header(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: &LeadingDockContext<'_>,
    collapsed: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let avail_w = ui.available_width().max(96.0);
    let header_h = tokens.metrics.min_hit_target_pt;
    let pad_x = tokens.metrics.space_md;
    let count = app.nav.family_nodes.len();
    let show_expand_btn = !collapsed && (count > 1 || state.family_focused_expanded);

    let (full_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, header_h), Sense::hover());
    let btn_w = tokens.metrics.min_hit_target_pt;
    let btn_rect =
        Rect::from_min_max(Pos2::new(full_rect.right() - pad_x - btn_w, full_rect.top()), Pos2::new(full_rect.right() - pad_x, full_rect.bottom()));
    let rect = if show_expand_btn {
        Rect::from_min_max(full_rect.min, Pos2::new((btn_rect.left() - tokens.metrics.space_xxs).max(full_rect.left() + btn_w), full_rect.bottom()))
    } else {
        full_rect
    };

    let mut resp = ui.interact(rect, ui.make_persistent_id("family_header_toggle"), if enabled { Sense::click() } else { Sense::hover() });
    // Distinct docked secondary sub-pane header (`#2.1`, `V3.6`, `V6.5`): full-width square-edged
    // bar on `surface_backdrop` with no heavy folder-style recessed grey pill and no phantom `+` slot.
    if enabled && resp.hovered() {
        let stroke = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            crate::egui_shell::ui_kit::control_stroke(tokens, true, false, true)
        } else {
            Stroke::NONE
        };
        crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, CornerRadius::ZERO, tokens.hover_bg, stroke, StrokeKind::Inside);
    }

    let hovered = enabled && resp.hovered();
    let header_fg = if !enabled {
        tokens.text_disabled
    } else if hovered {
        tokens.text_strong
    } else {
        tokens.text_muted
    };
    draw_disclosure_triangle(ui.painter(), Pos2::new(rect.left() + pad_x + tokens.metrics.space_xs, rect.center().y), collapsed, header_fg);

    let icon_rect = Rect::from_min_size(
        Pos2::new(rect.left() + pad_x + tokens.metrics.space_lg + tokens.metrics.space_xxs, rect.center().y - ICON_TEXT_PT * 0.5),
        Vec2::splat(ICON_TEXT_PT),
    );
    let family_palette = IconPalette::from_colors(header_fg, header_fg, header_fg);
    paint_icon_with_palette(ui.painter(), icon_rect, IconId::GitFork, IconWeight::Regular, family_palette);

    let family_title = tr(&app.locale, "nav.family");
    let label = format!("{family_title} ({count})");
    let text_x = icon_rect.right() + tokens.metrics.space_xs;
    let count_str = count.to_string();
    let small_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let count_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let count_galley = ui.painter().layout_no_wrap(count_str, small_font.clone(), count_fg);
    let count_right = if show_expand_btn { rect.right() - tokens.metrics.space_xs } else { rect.right() - pad_x };
    let count_w = count_galley.size().x;
    let text_max_w = (count_right - count_w - text_x - tokens.metrics.space_md).max(tokens.metrics.space_xl);
    let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(ui.painter(), family_title, small_font, header_fg, text_max_w, true);
    ui.painter().with_clip_rect(rect.shrink(tokens.metrics.space_xxs)).galley(
        Pos2::new(text_x, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley)),
        galley,
        header_fg,
    );
    ui.painter().galley(
        Pos2::new(count_right - count_w, crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &count_galley)),
        count_galley,
        count_fg,
    );

    if elided {
        resp = show_tooltip(&resp, tokens, TooltipSpec::new(&label));
    }

    // The disclosure state is exposed via `set_expanded`; keep the accessible name the full,
    // un-ellipsized title without a decorative arrow glyph.
    let a11y_lbl = label.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_lbl.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(!collapsed));
    let disabled_reason = (!enabled).then(|| tr(&app.locale, "tooltip.disabled.close_dialog"));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: "family.header.toggle",
            role: "button",
            label: &label,
            command_id: Some("ui.family.toggle"),
            value: Some(json!({
                "selected": !collapsed,
                "collapsed": collapsed,
                "expanded": !collapsed,
                "focused_expanded": state.family_focused_expanded,
                "count": count,
                "sub_pane": true,
                "count_right_pt": count_right,
            })),
            enabled,
            disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized: elided,
            full_label: elided.then_some(&label),
        },
    );
    if resp.clicked() && enabled {
        intents.push_ui("ui.family.toggle", json!({}));
    }

    if show_expand_btn {
        let focused_expanded = state.family_focused_expanded;
        let mut exp_resp =
            ui.interact(btn_rect, ui.make_persistent_id("family_header_expand"), if enabled { Sense::click() } else { Sense::hover() });
        let btn_radius = CornerRadius::same(tokens.metrics.radius_md);
        crate::egui_shell::ui_kit::paint_interactive_chrome(
            ui,
            btn_rect,
            tokens,
            crate::egui_shell::ui_kit::InteractiveChromeSpec {
                radius: btn_radius,
                base_bg: egui::Color32::TRANSPARENT,
                base_border: None,
                hovered: enabled && exp_resp.hovered(),
                selected: focused_expanded,
                pressed: enabled && exp_resp.is_pointer_button_down_on(),
                enabled,
            },
        );
        if focused_expanded && enabled {
            crate::egui_shell::ui_kit::paint_rect_snapped(
                ui.painter(),
                btn_rect,
                btn_radius,
                egui::Color32::TRANSPARENT,
                Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent),
                StrokeKind::Inside,
            );
        }
        let exp_fg = if !enabled {
            tokens.text_disabled
        } else if focused_expanded {
            tokens.selected_accent_text()
        } else if exp_resp.hovered() {
            tokens.text_strong
        } else {
            tokens.text_muted
        };
        paint_icon_at(ui.painter(), btn_rect.center(), ICON_TEXT_PT, IconId::SwapVertical, IconWeight::Regular, exp_fg);
        let exp_lbl = if focused_expanded { "Restore Family height" } else { "Expand Family pane" };
        let exp_summary =
            if focused_expanded { "Return Family pane to automatic height" } else { "Expand Family pane to 70% height for large lineages" };
        exp_resp = show_tooltip(&exp_resp, tokens, TooltipSpec { title: exp_lbl, shortcut: None, summary: Some(exp_summary), disabled_reason });
        let a11y_exp = exp_lbl.to_owned();
        exp_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, focused_expanded, a11y_exp.clone()));
        meta.record_response(
            ui,
            &exp_resp,
            FrameInspectEntryInput {
                widget_id: "family.header.expand",
                role: "button",
                label: exp_lbl,
                command_id: None,
                value: Some(json!({ "selected": focused_expanded, "expanded": focused_expanded })),
                enabled,
                disabled_reason,
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if exp_resp.clicked() && enabled {
            state.family_focused_expanded = !state.family_focused_expanded;
            if state.family_focused_expanded {
                state.family_split_user_pinned = false;
            }
        }
    }
}

fn paint_family_top_divider(ui: &mut egui::Ui, tokens: &Tokens) {
    let strip_rect = ui.available_rect_before_wrap();
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        strip_rect.left(),
        strip_rect.right(),
        ui.cursor().top(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
    ui.add_space(tokens.metrics.stroke_thin_pt);
}

pub(super) fn render_family_collapsed_strip(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: &LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    ui.spacing_mut().item_spacing.y = 0.0;
    paint_family_top_divider(ui, tokens);
    ui.add_space(tokens.metrics.space_xxs);
    render_family_header(ui, app, state, ctx_in, true, meta, intents);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FamilyGroupKind {
    Upstream,
    Anchor,
    Downstream,
}

impl FamilyGroupKind {
    const fn heading(self) -> &'static str {
        match self {
            Self::Upstream => "Upstream",
            Self::Anchor => "Anchor",
            Self::Downstream => "Downstream",
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Upstream => "upstream",
            Self::Anchor => "anchor",
            Self::Downstream => "downstream",
        }
    }
}

fn group_family_nodes(nodes: &[FamilyPaneNode]) -> Vec<(FamilyGroupKind, Vec<&FamilyPaneNode>)> {
    let mut upstream: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Upstream).collect();
    let anchors: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Anchor).collect();
    let mut downstream: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Downstream).collect();

    // Order upstream and downstream by scientific pipeline stage (Data -> Info -> Results -> Graphs -> Layouts),
    // breaking ties by hop distance and title so multi-source DAGs read honestly without linear-chain artifacts.
    upstream
        .sort_by(|a, b| section_rank(a.section).cmp(&section_rank(b.section)).then(b.hop_distance.cmp(&a.hop_distance)).then(a.title.cmp(&b.title)));
    downstream
        .sort_by(|a, b| section_rank(a.section).cmp(&section_rank(b.section)).then(a.hop_distance.cmp(&b.hop_distance)).then(a.title.cmp(&b.title)));

    let mut groups = Vec::with_capacity(3);
    if !anchors.is_empty() {
        groups.push((FamilyGroupKind::Anchor, anchors));
    }
    if !upstream.is_empty() {
        groups.push((FamilyGroupKind::Upstream, upstream));
    }
    if !downstream.is_empty() {
        groups.push((FamilyGroupKind::Downstream, downstream));
    }
    groups
}

pub(super) fn render_family_pane(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    ctx_in: &LeadingDockContext<'_>,
    signals: &mut NavFrameSignals,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let locale = &app.locale;
    let pad_x = tokens.metrics.space_md;
    ui.spacing_mut().item_spacing.y = 0.0;

    paint_family_top_divider(ui, tokens);
    render_family_header(ui, app, state, ctx_in, false, meta, intents);
    ui.add_space(tokens.metrics.space_xxs);

    if app.nav.family_nodes.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(pad_x);
            ui.label(egui::RichText::new(tr(locale, "nav.family_empty")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        });
        return;
    }

    let groups = group_family_nodes(&app.nav.family_nodes);
    let show_group_headers = groups.len() > 1;
    let active_chain = compute_active_chain(app.document());
    let doc = app.document();
    let situated_info = resolve_paired_info_sheet(doc, doc.active_sheet_id.as_ref()).and_then(|info| summarize_info_sheet(info, locale));

    let info_cue_h = if situated_info.is_some() { 38.0 + 2.0 + tokens.metrics.space_xxs } else { 0.0 };
    let needs_vscroll = estimate_family_scroll_content_height(app, tokens) + info_cue_h > ui.available_height() + 1.0;
    let row_pad_left = tokens.metrics.space_sm;
    let row_pad_right = if needs_vscroll { pad_x + tokens.metrics.space_xs } else { tokens.metrics.space_sm };
    let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, tokens);
    let fam_scroll = egui::ScrollArea::vertical().id_salt("leading_family_scroll").animated(false).auto_shrink([false, false]).show(ui, |ui| {
        saved_scroll.restore(ui);
        ui.spacing_mut().item_spacing.y = 0.0;
        let row_w = (ui.available_width() - row_pad_left - row_pad_right).max(96.0);
        ui.horizontal(|ui| {
            ui.add_space(row_pad_left);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = tokens.metrics.space_xxs;
                if let Some(info_summary) = situated_info.as_ref() {
                    render_situated_info_cue(ui, row_w, info_summary, locale, ctx_in, meta, intents);
                    ui.add_space(2.0);
                }
                let mut row_idx = 0usize;
                for (group_idx, (group_kind, group_nodes)) in groups.iter().enumerate() {
                    if *group_kind != FamilyGroupKind::Anchor {
                        let preceded_by_anchor = group_idx > 0 && groups.get(group_idx - 1).is_some_and(|(k, _)| *k == FamilyGroupKind::Anchor);
                        if preceded_by_anchor {
                            render_family_anchor_divider(ui, row_w, tokens);
                        }
                        if show_group_headers {
                            render_family_group_heading(
                                ui,
                                *group_kind,
                                group_nodes.len(),
                                group_idx > 0 && !preceded_by_anchor,
                                row_w,
                                tokens,
                                enabled,
                            );
                        }
                    }
                    for node in group_nodes {
                        let idx = row_idx;
                        row_idx += 1;
                        render_family_node_row(
                            ui,
                            FamilyNodeRowCtx { app, doc, tokens, enabled, row_w, group_kind: *group_kind, node, idx, active_chain: &active_chain },
                            signals,
                            meta,
                            intents,
                        );
                    }
                }
                // `item_spacing.y` (`2 pt`) + `space_xs` (`4 pt`) = `6 pt` bottom breathing padding
                // so the final Family row never rests flush against the status bar divider.
                ui.add_space(tokens.metrics.space_xs);
            });
        });
    });
    saved_scroll.restore(ui);
    crate::egui_shell::ui_kit::paint_scroll_overflow_cue(
        ui,
        tokens,
        fam_scroll.inner_rect,
        fam_scroll.content_size,
        fam_scroll.state.clamped_offset(),
    );
}

fn render_family_anchor_divider(ui: &mut egui::Ui, row_w: f32, tokens: &Tokens) {
    let div_h = tokens.metrics.space_xs + tokens.metrics.stroke_thin_pt;
    let Some((div_rect, _)) = allocate_visible_slot(ui, Vec2::new(row_w, div_h), Sense::hover()) else {
        return;
    };
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        div_rect.left() + tokens.metrics.space_xs,
        div_rect.right() - tokens.metrics.space_xs,
        div_rect.center().y,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
}

/// Concise situated `Info`-sheet summary displayed inside the Family pane (`R36.10`, `DP6`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SituatedInfoSummary {
    pub sheet_id: SheetId,
    pub title: String,
    pub snippet: String,
    pub non_empty_constants: usize,
    pub tooltip: String,
}

/// Resolve the paired [`InfoSheet`] for the currently active sheet (Data, Result, Graph, or Layout).
/// Returns `None` when the active sheet is already an `InfoSheet` or has no paired `InfoSheet`.
#[must_use]
pub(crate) fn resolve_paired_info_sheet<'a>(doc: &'a ProjectDocument, active_sheet_id: Option<&SheetId>) -> Option<&'a InfoSheet> {
    let active_id = active_sheet_id?;
    if doc.info_sheet(active_id).is_some() {
        return None;
    }
    if let Some(info_id) = doc.paired_info_sheet_id(active_id) {
        return doc.info_sheet(info_id);
    }
    if let Some(ds) = doc.data_sheet(active_id) {
        return doc.info_sheets.iter().find(|info| info.linked_data_sheets.contains(&ds.id));
    }
    if let Some(gs) = doc.graph_sheet(active_id) {
        if let Some(info_id) = doc.paired_info_sheet_id(&gs.spec.primary_source_sheet_id) {
            return doc.info_sheet(info_id);
        }
        return doc.info_sheets.iter().find(|info| info.linked_data_sheets.contains(&gs.spec.primary_source_sheet_id));
    }
    if let Some(ls) = doc.layout_sheet(active_id) {
        for item in &ls.spec.items {
            let source_id = match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => doc.graph_sheet(graph_sheet_id).map(|g| &g.spec.primary_source_sheet_id),
                LayoutItem::LiveTable { source_sheet_id, .. } => Some(source_sheet_id),
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => None,
            };
            if let Some(src_id) = source_id {
                if let Some(info_id) = doc.paired_info_sheet_id(src_id)
                    && let Some(info) = doc.info_sheet(info_id)
                {
                    return Some(info);
                }
                if let Some(info) = doc.info_sheets.iter().find(|info| info.linked_data_sheets.contains(src_id)) {
                    return Some(info);
                }
            }
        }
    }
    None
}

fn format_constant_value(value: &ConstantValue) -> Option<String> {
    let text = value.display_text();
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn first_meaningful_note_line(notes: &str) -> Option<String> {
    for raw_line in notes.lines() {
        let stripped = raw_line.trim().trim_start_matches(['#', '-', '*', '>', ' ']).trim();
        if !stripped.is_empty() {
            return Some(stripped.to_owned());
        }
    }
    None
}

/// Build a concise situated summary for `info`, returning `None` when the sheet has neither
/// non-empty constants nor non-empty protocol notes.
#[must_use]
pub(crate) fn summarize_info_sheet(info: &InfoSheet, locale: &str) -> Option<SituatedInfoSummary> {
    let mut populated_constants = Vec::new();
    for c in &info.constants {
        if let Some(val_str) = format_constant_value(&c.value) {
            let entry = match c.units.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                Some(units) => format!("{}: {val_str} {units}", c.name.trim()),
                None => format!("{}: {val_str}", c.name.trim()),
            };
            populated_constants.push(entry);
        }
    }
    let note_line = first_meaningful_note_line(&info.notes_markdown);
    if populated_constants.is_empty() && note_line.is_none() {
        return None;
    }

    let snippet =
        if let Some(ref line) = note_line { line.clone() } else { populated_constants.iter().take(2).cloned().collect::<Vec<_>>().join(" · ") };

    let mut tooltip_lines = Vec::new();
    for entry in populated_constants.iter().take(6) {
        tooltip_lines.push(entry.clone());
    }
    let note_preview_lines: Vec<String> = info
        .notes_markdown
        .lines()
        .map(|l| l.trim().trim_start_matches(['#', '-', '*', '>', ' ']).trim())
        .filter(|l| !l.is_empty())
        .take(4)
        .map(str::to_owned)
        .collect();
    if !note_preview_lines.is_empty() {
        if !tooltip_lines.is_empty() {
            tooltip_lines.push(String::new());
        }
        tooltip_lines.extend(note_preview_lines);
    }
    tooltip_lines.push(String::new());
    tooltip_lines.push(tr(locale, "nav.family.info_open_hint").to_owned());

    Some(SituatedInfoSummary {
        sheet_id: info.id.clone(),
        title: info.title.clone(),
        snippet,
        non_empty_constants: populated_constants.len(),
        tooltip: tooltip_lines.join("\n"),
    })
}

fn render_situated_info_cue(
    ui: &mut egui::Ui,
    row_w: f32,
    summary: &SituatedInfoSummary,
    locale: &str,
    ctx_in: &LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let card_h = 38.0_f32;
    let Some((rect, mut resp)) = allocate_visible_slot(ui, Vec2::new(row_w, card_h), if enabled { Sense::click() } else { Sense::hover() }) else {
        return;
    };

    let radius = CornerRadius::same(tokens.metrics.radius_md);
    let fill = if enabled && resp.hovered() { tokens.hover_bg } else { tokens.surface_recessed };
    crate::egui_shell::ui_kit::paint_rect_snapped(
        ui.painter(),
        rect,
        radius,
        fill,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
        StrokeKind::Inside,
    );

    let line1_y = rect.top() + 12.0;
    let line2_y = rect.top() + 27.0;
    let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + 8.0, line1_y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let info_palette = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Blue, enabled, false);
    paint_icon_with_palette(ui.painter(), icon_rect, IconId::InfoCircle, IconWeight::Toolbar, info_palette);

    let text_left = icon_rect.right() + 5.0;
    let mut title_right = rect.right() - 6.0;
    if summary.non_empty_constants > 0 {
        let count_lbl = if summary.non_empty_constants == 1 {
            tr(locale, "nav.family.info_constants_one").to_owned()
        } else {
            tr(locale, "nav.family.info_constants_count").replace("{n}", &summary.non_empty_constants.to_string())
        };
        let count_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
        let count_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
        let count_galley = ui.painter().layout_no_wrap(count_lbl, count_font, count_fg);
        let count_w = count_galley.size().x.min((rect.right() - text_left) * 0.45);
        let count_x = rect.right() - 6.0 - count_w;
        ui.painter()
            .with_clip_rect(Rect::from_min_max(Pos2::new(count_x, rect.top() + 2.0), Pos2::new(rect.right() - 4.0, rect.top() + 20.0)))
            .galley(Pos2::new(count_x, line1_y - count_galley.size().y * 0.5), count_galley, count_fg);
        title_right = count_x - 4.0;
    }

    let title_max_w = (title_right - text_left).max(16.0);
    let title_fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
    let (title_galley, title_elided) = crate::egui_shell::ui_kit::elided_galley(
        ui.painter(),
        &summary.title,
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        title_fg,
        title_max_w,
        false,
    );
    ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(text_left, rect.top() + 2.0), Pos2::new(title_right, rect.top() + 20.0))).galley(
        Pos2::new(text_left, line1_y - title_galley.size().y * 0.5),
        title_galley,
        title_fg,
    );

    let snippet_max_w = (rect.right() - 6.0 - text_left).max(16.0);
    let snippet_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let (snippet_galley, snippet_elided) = crate::egui_shell::ui_kit::elided_galley(
        ui.painter(),
        &summary.snippet,
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        snippet_fg,
        snippet_max_w,
        false,
    );
    ui.painter()
        .with_clip_rect(Rect::from_min_max(Pos2::new(text_left, rect.top() + 19.0), Pos2::new(rect.right() - 4.0, rect.bottom() - 2.0)))
        .galley(Pos2::new(text_left, line2_y - snippet_galley.size().y * 0.5), snippet_galley, snippet_fg);

    let tip_title = format!("{}: {}", tr(locale, "nav.family.info_cue_label"), summary.title);
    resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec {
            title: &tip_title,
            shortcut: None,
            summary: Some(summary.tooltip.as_str()),
            disabled_reason: (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")),
        },
    );

    if resp.clicked() && enabled {
        intents.push_engine("sheet.select", json!({ "sheet_id": summary.sheet_id.as_str(), "mode": "family" }));
    }

    let a11y_label = format!("{tip_title} — {}", summary.snippet);
    let a11y_clone = a11y_label.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_clone.clone()));
    let any_elided = title_elided || snippet_elided;
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: "family.info_cue",
            role: "button",
            label: &a11y_label,
            command_id: Some("sheet.select"),
            value: Some(json!({
                "sheet_id": summary.sheet_id.as_str(),
                "title": summary.title,
                "snippet": summary.snippet,
                "non_empty_constants": summary.non_empty_constants,
            })),
            enabled,
            disabled_reason: (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")),
            z_layer: ZLayer::Workspace,
            ellipsized: any_elided,
            full_label: any_elided.then_some(a11y_label.as_str()),
        },
    );
}

fn order_family_nodes(nodes: &[FamilyPaneNode]) -> Vec<(usize, &FamilyPaneNode)> {
    let mut upstream: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Upstream).collect();
    let anchors: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Anchor).collect();
    let mut downstream: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Downstream).collect();
    upstream.sort_by(|a, b| b.hop_distance.cmp(&a.hop_distance).then(a.title.cmp(&b.title)));
    downstream
        .sort_by(|a, b| a.hop_distance.cmp(&b.hop_distance).then(section_rank(a.section).cmp(&section_rank(b.section))).then(a.title.cmp(&b.title)));
>>>>>>> 7bd8ea9c (Add Welcome Hub project summaries, reopen stale rollup, and situated Info cues (R36.10))

fn render_family_group_heading(
    ui: &mut egui::Ui,
    group_kind: FamilyGroupKind,
    count: usize,
    add_top_gap: bool,
    row_w: f32,
    tokens: &Tokens,
    enabled: bool,
) {
    if add_top_gap {
        ui.add_space(tokens.metrics.space_xs);
    }
    let grp_h = tokens.metrics.font_ui_small_pt + tokens.metrics.space_xs;
    let Some((grp_rect, _)) = allocate_visible_slot(ui, Vec2::new(row_w, grp_h), Sense::hover()) else {
        return;
    };
    let grp_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let grp_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let grp_text = if count > 1 { format!("{} ({count})", group_kind.heading()) } else { group_kind.heading().to_owned() };
    let grp_galley = ui.painter().layout_no_wrap(grp_text, grp_font, grp_fg);
    ui.painter().galley(
        Pos2::new(
            grp_rect.left() + tokens.metrics.space_xs,
            crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), grp_rect, &grp_galley),
        ),
        grp_galley,
        grp_fg,
    );
}

struct FamilyNodeRowCtx<'a> {
    app: &'a UiApp,
    doc: &'a ProjectDocument,
    tokens: &'a Tokens,
    enabled: bool,
    row_w: f32,
    group_kind: FamilyGroupKind,
    node: &'a FamilyPaneNode,
    idx: usize,
    active_chain: &'a BTreeSet<SheetId>,
}

fn render_family_node_row(
    ui: &mut egui::Ui,
    ctx: FamilyNodeRowCtx<'_>,
    signals: &mut NavFrameSignals,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FamilyNodeRowCtx { app, doc, tokens, enabled, row_w, group_kind, node, idx, active_chain } = ctx;
    let show_sub = node.has_duplicate_title && node.subtitle.is_some();
    let row_h = if show_sub { 36.0_f32 } else { tokens.metrics.min_hit_target_pt };
    let Some((rect, mut resp)) = allocate_visible_slot(ui, Vec2::new(row_w, row_h), if enabled { Sense::click() } else { Sense::hover() }) else {
        return;
    };
    let in_chain = node.is_active || node.is_anchor || active_chain.contains(&node.sheet_id);

    // Eliminate double primary selection (`#2.2`): Family never draws primary
    // `active_bg` or a leading accent bar; hover gets `hover_bg` only.
    if enabled {
        crate::egui_shell::widgets::paint_hover_row(ui, rect, CornerRadius::same(tokens.metrics.radius_md), resp.hovered(), false, tokens);
    }

    let line1_y = if show_sub { rect.top() + tokens.metrics.space_lg } else { rect.center().y };
    // Quiet current-focus indicator (`#2.2`, `V2.5`): subtle leading dot +
    // semibold `text_strong` title + icon weight, without mimicking primary selection.
    if node.is_active {
        let dot_col = if enabled { tokens.accent } else { tokens.text_disabled };
        ui.painter().circle_filled(Pos2::new(rect.left() + 2.5, line1_y), 2.0, dot_col);
    }

    // Flat aligned sheet-type icon (`#2.3`, `#2.5`): no misleading L-connectors
    // and real `enabled` forwarded to `paint_nav_sheet_icon`.
    let icon_x = rect.left() + tokens.metrics.space_sm;
    let icon_rect = Rect::from_min_size(Pos2::new(icon_x, line1_y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let icon_tone = if node.is_active { NavIconTone::CurrentFocus } else { NavIconTone::Neutral };
    paint_nav_sheet_icon(ui.painter(), icon_rect, doc, node.section, &node.sheet_id, tokens, enabled, icon_tone);

    let source_count = direct_upstream_sources(doc, &node.sheet_id).len();
    // Compact multi-source badge (`2→`, ~15–18 pt) with tight right-margin reserve so long
    // titles like `Endpoint Efficacy at 100 nM` do not clip mid-number while exposing full
    // wording in tooltips and AccessKit.
    let trailing_badge = (source_count > 1).then(|| format!("{source_count}\u{2192}"));
    let dep_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let badge_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let badge_galley = trailing_badge.as_deref().map(|lbl| ui.painter().layout_no_wrap(lbl.to_owned(), dep_font, badge_fg));
    let badge_reserve = badge_galley.as_ref().map_or(tokens.metrics.space_xs, |g| g.size().x + tokens.metrics.space_xs);

    let text_x = icon_rect.right() + tokens.metrics.space_xxs + 1.0;
    let max_text_w = (rect.right() - text_x - badge_reserve).max(tokens.metrics.space_xl);
    let fg = if !enabled {
        tokens.text_disabled
    } else if node.is_active {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let title_font = if node.is_active {
        crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens)
    } else {
        FontId::proportional(tokens.metrics.font_ui_body_pt)
    };
    let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(ui.painter(), &node.title, title_font, fg, max_text_w, true);
    let line1_bot = if show_sub { rect.top() + 20.0 } else { rect.bottom() };
    let title_y =
        if show_sub { line1_y - galley.size().y * 0.5 } else { crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley) };
    ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(text_x, rect.top()), Pos2::new(rect.right() - badge_reserve, line1_bot))).galley(
        Pos2::new(text_x, title_y),
        galley,
        fg,
    );

    if let Some(badge_galley) = badge_galley {
        let badge_y = if show_sub {
            line1_y - badge_galley.size().y * 0.5
        } else {
            crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), rect, &badge_galley)
        };
        ui.painter().galley(Pos2::new(rect.right() - badge_galley.size().x - 1.0, badge_y), badge_galley, badge_fg);
    }

    if show_sub && let Some(sub) = node.subtitle.as_deref() {
        let sub_localized = super::tree_rows::localize_nav_subtitle(&app.locale, sub);
        let sub_max_w = (rect.right() - text_x - tokens.metrics.space_xs).max(tokens.metrics.space_xl);
        // Keep secondary subtitle at full verified WCAG contrast (`#2.8`).
        let sub_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
        let (sub_galley, _) = crate::egui_shell::ui_kit::elided_galley(
            ui.painter(),
            &sub_localized,
            FontId::proportional(tokens.metrics.font_ui_small_pt),
            sub_fg,
            sub_max_w,
            true,
        );
        ui.painter()
            .with_clip_rect(Rect::from_min_max(
                Pos2::new(text_x, rect.top() + 19.0),
                Pos2::new(rect.right() - tokens.metrics.space_xs, rect.bottom() - tokens.metrics.space_xxs),
            ))
            .galley(Pos2::new(text_x, rect.top() + 20.0), sub_galley, sub_fg);
    }

    let mut fam_summary = build_sheet_hover_summary(doc, &node.sheet_id, node.subtitle.as_deref(), &app.locale);
    if source_count > 1 {
        let old_tag = format!("Sources ({source_count}):");
        let new_tag = format!("{source_count} upstream sources:");
        if fam_summary.contains(&old_tag) {
            fam_summary = fam_summary.replace(&old_tag, &new_tag);
        } else if fam_summary.is_empty() {
            fam_summary = format!("{source_count} upstream sources");
        } else {
            fam_summary = format!("{fam_summary} • {source_count} upstream sources");
        }
    }
    if node.is_active {
        fam_summary = if fam_summary.is_empty() { String::from("Current sheet") } else { format!("Current sheet • {fam_summary}") };
    }
    let fam_disabled_reason = (!enabled).then(|| tr(&app.locale, "tooltip.disabled.close_dialog"));
    let fam_spec = TooltipSpec {
        title: &node.title,
        shortcut: None,
        summary: (!fam_summary.is_empty()).then_some(fam_summary.as_str()),
        disabled_reason: fam_disabled_reason,
    };
    resp = if source_count > 1 || node.is_active {
        show_domain_tooltip(&resp, tokens, &node.title, elided, fam_spec)
    } else {
        show_tooltip_for_control(&resp, tokens, &node.title, elided, fam_spec)
    };

    if resp.hovered() {
        signals.any_row_hovered_family = Some(node.sheet_id.clone());
    }
    if resp.clicked() && enabled {
        let mode = if node.section == SheetSection::Data { "navigator" } else { "family" };
        intents.push_engine("sheet.select", json!({ "sheet_id": node.sheet_id.as_str(), "mode": mode }));
    }

    let wid = format!("family.node.{}", node.sheet_id.as_str());
    let a11y_lbl = match (node.is_active, source_count > 1) {
        (true, true) => format!("{} (current, {source_count} upstream sources)", node.title),
        (true, false) => format!("{} (current)", node.title),
        (false, true) => format!("{} ({source_count} upstream sources)", node.title),
        (false, false) => node.title.clone(),
    };
    let a11y_widget_lbl = a11y_lbl.clone();
    let active = node.is_active;
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::TreeItem, enabled, active, a11y_widget_lbl.clone()));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: &wid,
            role: "treeitem",
            label: &a11y_lbl,
            command_id: Some("sheet.select"),
            value: Some(json!({
                "sheet_id": node.sheet_id.as_str(),
                "idx": idx,
                "in_chain": in_chain,
                "is_current": node.is_active,
                "primary_selected": false,
                "relation": group_kind.as_str(),
                "source_count": source_count,
                "title_max_w_pt": max_text_w,
                "row_h": row_h,
            })),
            enabled,
            disabled_reason: fam_disabled_reason,
            z_layer: ZLayer::Workspace,
            ellipsized: elided,
            full_label: elided.then_some(a11y_lbl.as_str()),
        },
    );
}

const fn section_rank(s: SheetSection) -> u8 {
    match s {
        SheetSection::Data => 0,
        SheetSection::Info => 1,
        SheetSection::Analyses => 2,
        SheetSection::Graphs => 3,
        SheetSection::Layouts => 4,
    }
}

fn compute_active_chain(doc: &ProjectDocument) -> BTreeSet<SheetId> {
    let mut chain = BTreeSet::new();
    let Some(active) = doc.active_sheet_id.clone() else {
        return chain;
    };
    chain.insert(active.clone());
    if let Some(res) = doc.result_sheet(&active)
        && let Some(src) = &res.analysis.source_sheet_id
    {
        chain.insert(src.clone());
    }
    if let Some(graph) = doc.graph_sheet(&active) {
        for s in &graph.spec.series {
            chain.insert(s.source_sheet_id.clone());
        }
    }
    if let Some(layout) = doc.layout_sheet(&active) {
        for item in &layout.spec.items {
            match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => {
                    chain.insert(graph_sheet_id.clone());
                }
                LayoutItem::LiveTable { source_sheet_id, .. } => {
                    chain.insert(source_sheet_id.clone());
                }
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {}
            }
        }
    }
    chain
}

fn push_unique_source_title(doc: &ProjectDocument, sheet_id: &SheetId, seen: &mut BTreeSet<SheetId>, out: &mut Vec<String>) {
    if seen.insert(sheet_id.clone()) {
        out.push(doc_sheet_title(doc, sheet_id).unwrap_or(sheet_id.as_str()).to_owned());
    }
}

pub(super) fn build_sheet_hover_summary(doc: &ProjectDocument, sheet_id: &SheetId, fallback_sub: Option<&str>, locale: &str) -> String {
    if let Some(ds) = doc.data_sheet(sheet_id) {
        let arch = crate::i18n::table_kind_label(locale, ds.kind());
        let dims = format!("{}×{}", ds.archetype.row_count(), ds.archetype.column_count());
        let mut seen = BTreeSet::new();
        let mut linked_srcs = Vec::new();
        for reg in &ds.linked_regions {
            if let Some(up_id) = reg.spec.source.upstream_sheet_id() {
                push_unique_source_title(doc, up_id, &mut seen, &mut linked_srcs);
            }
        }
        return if linked_srcs.is_empty() {
            format!("{arch} • {dims}")
        } else {
            format!("{arch} • {dims} • Sources ({}): {}", linked_srcs.len(), linked_srcs.join(", "))
        };
    }
    if let Some(info) = doc.info_sheet(sheet_id) {
        if let Some(summary) = summarize_info_sheet(info, locale) {
            return format!("Info • {}", summary.snippet);
        }
        return format!("Info • {} constants", info.constants.len());
    }
    if let Some(rs) = doc.result_sheet(sheet_id) {
        if let Some(src_id) = rs.analysis.source_sheet_id.as_ref() {
            let src_title = doc_sheet_title(doc, src_id).unwrap_or(src_id.as_str());
            return format!("Result • Source: {src_title}");
        }
        return String::from("Result • Imported");
    }
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        let kind_lbl = crate::workspace_nav::graph_kind_label(&gs.spec);
        let srcs: Vec<String> =
            direct_upstream_sources(doc, sheet_id).into_iter().map(|id| doc_sheet_title(doc, &id).unwrap_or(id.as_str()).to_owned()).collect();
        return if srcs.is_empty() {
            format!("Graph ({kind_lbl}) • {} series", gs.spec.series.len())
        } else {
            format!("Graph ({kind_lbl}) • Sources ({}): {}", srcs.len(), srcs.join(", "))
        };
    }
    if let Some(ls) = doc.layout_sheet(sheet_id) {
        let srcs: Vec<String> =
            direct_upstream_sources(doc, sheet_id).into_iter().map(|id| doc_sheet_title(doc, &id).unwrap_or(id.as_str()).to_owned()).collect();
        return if srcs.is_empty() {
            format!("Page Layout • {} panels", ls.spec.items.len())
        } else {
            format!("Page Layout ({} panels) • Sources ({}): {}", ls.spec.items.len(), srcs.len(), srcs.join(", "))
        };
    }
    fallback_sub.map(str::trim).unwrap_or("").to_owned()
}

/// Unique direct upstream source sheets feeding `sheet_id` (ordered by pipeline stage and title),
/// used identically by Family multi-source badges and hover summaries so source counts stay honest (`#2.3`).
pub(super) fn direct_upstream_sources(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<SheetId> {
    let mut raw: Vec<SheetId> = if let Some(ds) = doc.data_sheet(sheet_id) {
        let mut seen = BTreeSet::new();
        let mut linked = Vec::new();
        for reg in &ds.linked_regions {
            if let Some(up_id) = reg.spec.source.upstream_sheet_id()
                && up_id != sheet_id
                && doc.sheet_section(up_id).is_some()
                && seen.insert(up_id.clone())
            {
                linked.push(up_id.clone());
            }
        }
        linked
    } else if doc.info_sheet(sheet_id).is_some() {
        Vec::new()
    } else {
        doc.upstream_dependencies(sheet_id).into_iter().filter(|id| id != sheet_id && doc.sheet_section(id).is_some()).collect()
    };
    raw.sort_by(|a, b| {
        let ra = doc.sheet_section(a).map_or(u8::MAX, section_rank);
        let rb = doc.sheet_section(b).map_or(u8::MAX, section_rank);
        let ta = doc_sheet_title(doc, a).unwrap_or(a.as_str());
        let tb = doc_sheet_title(doc, b).unwrap_or(b.as_str());
        ra.cmp(&rb).then(ta.cmp(tb)).then(a.cmp(b))
    });
    raw
}

pub(super) fn update_family_hover_preview_timer(
    ui: &egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    input: FamilyHoverPreviewInput<'_>,
    meta: &mut FrameInspectMeta,
    report: &mut LeadingDockFrameReport,
) {
    let FamilyHoverPreviewInput { hovered_family, tokens, dock_rect, rtl_mirrored } = input;
    let dismiss = ui.ctx().input(|i| {
        i.pointer.any_down() || i.smooth_scroll_delta.length_sq() > 0.25 || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))
    });
    let now = ui.ctx().input(|i| i.time);
    let hover_delay_sec = f64::from(ui.style().interaction.tooltip_delay).clamp_or_lo(0.05, 5.0);
    match if dismiss { None } else { hovered_family } {
        Some(id) => {
            if state.hover_preview_sheet_id.as_ref() == Some(&id) {
                let start = state.hover_started_sec.unwrap_or(now);
                let elapsed = (now - start).max(0.0);
                if elapsed >= hover_delay_sec {
                    state.hover_preview_active = true;
                } else {
                    state.hover_preview_active = false;
                    ui.ctx().request_repaint_after(Duration::from_secs_f64((hover_delay_sec - elapsed).max(0.016)));
                }
            } else {
                state.hover_preview_sheet_id = Some(id);
                state.hover_started_sec = Some(now);
                state.hover_preview_active = false;
                ui.ctx().request_repaint_after(Duration::from_secs_f64(hover_delay_sec));
            }
        }
        None => {
            state.hover_preview_sheet_id = None;
            state.hover_started_sec = None;
            state.hover_preview_active = false;
        }
    }

    if state.hover_preview_active
        && let Some(ref preview_id) = state.hover_preview_sheet_id
    {
        let screen = ui.ctx().content_rect();
        let x = if rtl_mirrored {
            (dock_rect.left() - 212.0).clamp_or_lo(screen.left() + 8.0, (screen.right() - 212.0).max(screen.left() + 8.0))
        } else {
            (dock_rect.right() + 8.0).min(screen.right() - 228.0).max(screen.left() + 8.0)
        };
        let y = (dock_rect.bottom() - 156.0).max(screen.top() + 36.0);
        let card_pos = Pos2::new(x, y);
        let mut preview_summary = String::new();
        let area_resp = egui::Area::new(Id::unique("family_hover_preview_card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(card_pos)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::NONE
                    .fill(tokens.surface_bg)
                    .stroke(Stroke::new(1.0, tokens.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(204.0);
                        preview_summary = render_hover_preview_contents(ui, app.document(), preview_id, tokens);
                    });
            });
        report.hover_preview_rect_pt = Some(area_resp.response.rect);
        let title = doc_sheet_title(app.document(), preview_id).unwrap_or(preview_id.as_str()).to_owned();
        let hover_resp = area_resp.response;
        let a11y_title = title.clone();
        hover_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Tooltip, true, a11y_title.clone()));
        meta.record_response(
            ui,
            &hover_resp,
            FrameInspectEntryInput {
                widget_id: "family.hover_preview",
                role: "tooltip",
                label: &title,
                command_id: None,
                value: Some(json!({ "sheet_id": preview_id.as_str(), "summary": preview_summary })),
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Tooltip,
                ellipsized: false,
                full_label: None,
            },
        );
    }
}

fn render_hover_preview_contents(ui: &mut egui::Ui, doc: &ProjectDocument, sheet_id: &SheetId, tokens: &Tokens) -> String {
    let title = doc_sheet_title(doc, sheet_id).unwrap_or(sheet_id.as_str());
    ui.label(egui::RichText::new(title).font(crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
    if let Some(ds) = doc.data_sheet(sheet_id) {
        let kind_lbl = crate::i18n::table_kind_label(tokens.locale, ds.archetype.kind());
        let summary = format!("Data ({kind_lbl}) • {}×{}", ds.archetype.row_count(), ds.archetype.column_count());
        ui.label(egui::RichText::new(&summary).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        if ds.frozen {
            ui.label(egui::RichText::new("Frozen").size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        }
        return summary;
    }
    if let Some(res) = doc.result_sheet(sheet_id) {
        let (status, status_color) = match &res.status {
            ResultStatus::UpToDate => ("Up-to-date", tokens.text_muted),
            ResultStatus::Dirty => ("Dirty (recalc pending)", tokens.warning),
            ResultStatus::Imported => ("Imported snapshot", tokens.text_muted),
            ResultStatus::ImportedStale => ("Imported (stale)", tokens.stale),
            ResultStatus::Failed { .. } => ("Failed", tokens.error),
        };
        let summary = format!("Result • {status}");
        ui.label(egui::RichText::new(&summary).size(tokens.metrics.font_ui_small_pt).color(status_color));
        if let curvebook_doc::ResultProvenance::Imported { source_format, original_kind_label, .. } = &res.provenance {
            ui.label(
                egui::RichText::new(format!("{source_format} • {original_kind_label}"))
                    .size(tokens.metrics.font_ui_small_pt)
                    .color(tokens.text_muted),
            );
            let note = if matches!(res.status, ResultStatus::ImportedStale) {
                crate::i18n::tr_or_fallback(tokens.locale, "results.imported.stale_suffix", "stale: upstream data changed")
            } else {
                crate::i18n::tr_or_fallback(tokens.locale, "results.imported.not_computed", "not computed by CurveBook")
            };
            ui.label(egui::RichText::new(note).size(tokens.metrics.font_ui_small_pt).color(status_color));
        }
        if res.scalars.is_empty() && !res.tabs.is_empty() {
            ui.label(egui::RichText::new(format!("{} tab(s)", res.tabs.len())).size(tokens.metrics.font_ui_small_pt).color(tokens.text_primary));
        } else {
            for scalar in res.scalars.iter().take(2) {
                ui.label(
                    egui::RichText::new(format!("{}: {}", scalar.key, crate::dialogs_canvas::format_compact_f64(scalar.value)))
                        .size(tokens.metrics.font_ui_small_pt)
                        .color(tokens.text_primary),
                );
            }
        }
        return summary;
    }
    if let Some(graph) = doc.graph_sheet(sheet_id) {
        let kind_lbl = crate::workspace_nav::graph_kind_label(&graph.spec);
        let summary = format!("Graph ({kind_lbl}) • {} series", graph.spec.series.len());
        ui.label(egui::RichText::new(&summary).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        let (plot_r, _) = ui.allocate_exact_size(Vec2::new(184.0, 44.0), Sense::hover());
        ui.painter().rect_filled(plot_r, CornerRadius::same(tokens.metrics.radius_md), tokens.paper_white);
        ui.painter().rect_stroke(plot_r, CornerRadius::same(tokens.metrics.radius_md), Stroke::new(1.0, tokens.divider), StrokeKind::Inside);
        let p0 = Pos2::new(plot_r.left() + 12.0, plot_r.bottom() - 10.0);
        let p1 = Pos2::new(plot_r.center().x, plot_r.center().y - 4.0);
        let p2 = Pos2::new(plot_r.right() - 14.0, plot_r.top() + 10.0);
        ui.painter().line_segment([p0, p1], Stroke::new(1.5, tokens.accent_strong));
        ui.painter().line_segment([p1, p2], Stroke::new(1.5, tokens.accent_strong));
        return summary;
    }
    if let Some(info) = doc.info_sheet(sheet_id) {
        let summary = format!("Info • {} constants", info.constants.len());
        ui.label(egui::RichText::new(&summary).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        return summary;
    }
    if let Some(layout) = doc.layout_sheet(sheet_id) {
        let summary = format!("Layout • {} items", layout.spec.items.len());
        ui.label(egui::RichText::new(&summary).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        return summary;
    }
    String::new()
}
