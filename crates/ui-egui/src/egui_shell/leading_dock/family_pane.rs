//! Scoped Family lineage pane, active-chain ordering, and delayed hover-preview card.

use std::collections::BTreeSet;
use std::time::Duration;

use curvebook_doc::{LayoutItem, ProjectDocument, ResultStatus, SheetId, SheetSection};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette};
use crate::egui_shell::ui_kit::{TooltipSpec, show_domain_tooltip, show_tooltip, show_tooltip_for_control};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, doc_sheet_title};
use crate::inspect::ZLayer;
use crate::tr;
use crate::workspace_nav::{FamilyPaneNode, FamilyRelation};

use super::state::{FamilyHoverPreviewInput, NavFrameSignals};
use super::tree_rows::{allocate_visible_slot, draw_disclosure_triangle, paint_nav_sheet_icon};
use super::{LeadingDockContext, LeadingDockEguiState, LeadingDockFrameReport};

fn render_family_header(
    ui: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    enabled: bool,
    collapsed: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let pad_x = tokens.metrics.space_sm;
    let row_w = (ui.available_width() - pad_x * 2.0 - 4.0).max(96.0);
    let header_h = 26.0_f32;

    ui.horizontal(|ui| {
        ui.add_space(pad_x);
        let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(row_w, header_h), if enabled { Sense::click() } else { Sense::hover() });
        let pill_r = CornerRadius::same(tokens.metrics.radius_md);
        ui.painter().rect_filled(rect, pill_r, tokens.surface_recessed);
        if enabled && resp.hovered() {
            ui.painter().rect_filled(rect, pill_r, tokens.hover_bg);
        }

        let tri_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
        draw_disclosure_triangle(ui.painter(), Pos2::new(rect.left() + 9.0, rect.center().y), collapsed, tri_fg);
        let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + 18.0, rect.center().y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
        let family_palette = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Purple, enabled, false);
        paint_icon_with_palette(ui.painter(), icon_rect, IconId::TreeStructure, IconWeight::Toolbar, family_palette);

        let family_title = tr(&app.locale, "nav.family");
        let count = app.nav.family_nodes.len();
        let label = format!("{family_title} ({count})");
        let text_x = icon_rect.right() + tokens.metrics.space_sm;
        let count_str = count.to_string();
        let count_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
        let count_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
        let count_galley = ui.painter().layout_no_wrap(count_str, count_font, count_fg);
        let badge_w = (count_galley.size().x + 10.0).max(18.0);
        let badge_h = 16.0_f32;
        let action_slot_w = 26.0_f32;
        let badge_right = rect.right() - action_slot_w - tokens.metrics.space_xs;
        let text_max_w = (badge_right - badge_w - text_x - tokens.metrics.space_sm).max(16.0);
        let header_fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
        let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(
            ui.painter(),
            family_title,
            crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens),
            header_fg,
            text_max_w,
            false,
        );
        ui.painter().with_clip_rect(rect.shrink(tokens.metrics.space_xxs)).galley(
            Pos2::new(text_x, rect.center().y - galley.size().y * 0.5),
            galley,
            header_fg,
        );
        let badge_rect = Rect::from_min_size(Pos2::new(badge_right - badge_w, rect.center().y - badge_h * 0.5), Vec2::new(badge_w, badge_h));
        ui.painter().rect_filled(badge_rect, CornerRadius::same(8), tokens.surface_bg);
        ui.painter().galley(
            Pos2::new(badge_rect.center().x - count_galley.size().x * 0.5, badge_rect.center().y - count_galley.size().y * 0.5),
            count_galley,
            count_fg,
        );

        if elided {
            resp = show_tooltip(&resp, tokens, TooltipSpec::new(&label));
        }

        let glyph = if collapsed { "▸" } else { "▾" };
        let a11y_lbl = format!("{glyph} {label}");
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_lbl.clone()));
        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(!collapsed));
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "family.header.toggle",
                role: "button",
                label: &label,
                command_id: Some("ui.family.toggle"),
                value: Some(json!({ "selected": !collapsed, "collapsed": collapsed, "expanded": !collapsed, "count": count })),
                enabled,
                disabled_reason: (!enabled).then(|| tr(&app.locale, "tooltip.disabled.close_dialog")),
                z_layer: ZLayer::Workspace,
                ellipsized: elided,
                full_label: elided.then_some(&label),
            },
        );
        if resp.clicked() && enabled {
            intents.push_ui("ui.family.toggle", json!({}));
        }
    });
}

pub(super) fn render_family_collapsed_strip(
    ui: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let strip_rect = ui.available_rect_before_wrap();
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        strip_rect.left(),
        strip_rect.right(),
        ui.cursor().top(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
    ui.add_space(1.0 + tokens.metrics.space_xs);
    render_family_header(ui, app, tokens, enabled, true, meta, intents);
}

pub(super) fn render_family_pane(
    ui: &mut egui::Ui,
    app: &UiApp,
    ctx_in: &LeadingDockContext<'_>,
    signals: &mut NavFrameSignals,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let locale = &app.locale;
    let pad_x = tokens.metrics.space_sm;

    ui.add_space(tokens.metrics.space_xs);
    render_family_header(ui, app, tokens, enabled, false, meta, intents);
    ui.add_space(2.0);

    if app.nav.family_nodes.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(pad_x);
            ui.label(egui::RichText::new(tr(locale, "nav.family_empty")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        });
        return;
    }

    let ordered = order_family_nodes(&app.nav.family_nodes);
    let active_chain = compute_active_chain(app.document());
    let doc = app.document();

    egui::ScrollArea::vertical().id_salt("leading_family_scroll").auto_shrink([false, false]).show(ui, |ui| {
        let row_w = (ui.available_width() - pad_x * 2.0 - 4.0).max(96.0);
        ui.horizontal(|ui| {
            ui.add_space(pad_x);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (idx, (depth, node)) in ordered.iter().enumerate() {
                    let show_sub = node.has_duplicate_title && node.subtitle.is_some();
                    let row_h = if show_sub { 36.0_f32 } else { tokens.metrics.min_hit_target_pt };
                    let Some((rect, mut resp)) =
                        allocate_visible_slot(ui, Vec2::new(row_w, row_h), if enabled { Sense::click() } else { Sense::hover() })
                    else {
                        continue;
                    };
                    let in_chain = node.is_active || node.is_anchor || active_chain.contains(&node.sheet_id);

                    if enabled {
                        crate::egui_shell::widgets::paint_hover_row(
                            ui,
                            rect,
                            CornerRadius::same(tokens.metrics.radius_md),
                            resp.hovered(),
                            node.is_active,
                            tokens,
                        );
                    } else if node.is_active {
                        ui.painter().rect_filled(rect, CornerRadius::same(tokens.metrics.radius_md), tokens.active_bg);
                    }

                    let line1_y = if show_sub { rect.top() + 12.0 } else { rect.center().y };
                    let indent = ((*depth).min(4) as f32) * 12.0;
                    let spine_x = rect.left() + 6.0 + indent * 0.5;
                    if *depth > 0 {
                        ui.painter().vline(spine_x, rect.top()..=line1_y, Stroke::new(1.0, if in_chain { tokens.accent } else { tokens.divider }));
                        ui.painter().hline(
                            spine_x..=(rect.left() + 10.0 + indent),
                            line1_y,
                            Stroke::new(1.0, if in_chain { tokens.accent } else { tokens.divider }),
                        );
                    }

                    let icon_x = rect.left() + 12.0 + indent;
                    let icon_rect = Rect::from_min_size(Pos2::new(icon_x, line1_y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
                    paint_nav_sheet_icon(ui.painter(), icon_rect, doc, node.section, &node.sheet_id, tokens, true, node.is_active, in_chain);

                    let multi_dep = multi_dependency_badge(doc, &node.sheet_id);
                    let badge_reserve = if multi_dep.is_some() { 56.0 } else { 4.0 };
                    let text_x = icon_rect.right() + 5.0;
                    let max_text_w = (rect.right() - text_x - badge_reserve).max(16.0);
                    let fg = if node.is_active {
                        tokens.selected_accent_text()
                    } else if in_chain {
                        tokens.text_strong
                    } else {
                        tokens.text_primary
                    };
                    let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(
                        ui.painter(),
                        &node.title,
                        FontId::proportional(tokens.metrics.font_ui_body_pt),
                        fg,
                        max_text_w,
                        false,
                    );
                    let line1_bot = if show_sub { rect.top() + 20.0 } else { rect.bottom() };
                    ui.painter()
                        .with_clip_rect(Rect::from_min_max(Pos2::new(text_x, rect.top()), Pos2::new(rect.right() - badge_reserve, line1_bot)))
                        .galley(Pos2::new(text_x, line1_y - galley.size().y * 0.5), galley, fg);

                    if let Some(dep_lbl) = multi_dep {
                        ui.painter().text(
                            Pos2::new(rect.right() - 4.0, line1_y),
                            egui::Align2::RIGHT_CENTER,
                            dep_lbl,
                            FontId::proportional(tokens.metrics.font_ui_small_pt),
                            tokens.text_muted,
                        );
                    }

                    if show_sub && let Some(sub) = node.subtitle.as_deref() {
                        let sub_localized: std::borrow::Cow<'_, str> = if let Some(rest) = sub.strip_prefix("From ") {
                            std::borrow::Cow::Owned(format!("{} {rest}", tr(&app.locale, "nav.origin_badge_prefix")))
                        } else {
                            std::borrow::Cow::Borrowed(sub)
                        };
                        let sub_max_w = (rect.right() - text_x - 4.0).max(16.0);
                        let sub_fg = if node.is_active { tokens.selected_accent_text().linear_multiply(0.88) } else { tokens.text_muted };
                        let (sub_galley, _) = crate::egui_shell::ui_kit::elided_galley(
                            ui.painter(),
                            &sub_localized,
                            FontId::proportional(tokens.metrics.font_ui_small_pt),
                            sub_fg,
                            sub_max_w,
                            false,
                        );
                        ui.painter()
                            .with_clip_rect(Rect::from_min_max(
                                Pos2::new(text_x, rect.top() + 19.0),
                                Pos2::new(rect.right() - 4.0, rect.bottom() - 2.0),
                            ))
                            .galley(Pos2::new(text_x, rect.top() + 20.0), sub_galley, sub_fg);
                    }
                    let fam_summary = build_sheet_hover_summary(doc, &node.sheet_id, node.subtitle.as_deref(), &app.locale);
                    let fam_disabled_reason = (!enabled).then(|| tr(&app.locale, "tooltip.disabled.close_dialog"));
                    let fam_spec = TooltipSpec {
                        title: &node.title,
                        shortcut: None,
                        summary: (!fam_summary.is_empty()).then_some(fam_summary.as_str()),
                        disabled_reason: fam_disabled_reason,
                    };
                    resp = if fam_summary.contains("Sources (") {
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
                    let a11y_lbl = node.title.clone();
                    let active = node.is_active;
                    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::TreeItem, enabled, active, a11y_lbl.clone()));
                    meta.record_response(
                        ui,
                        &resp,
                        FrameInspectEntryInput {
                            widget_id: &wid,
                            role: "treeitem",
                            label: &node.title,
                            command_id: Some("sheet.select"),
                            value: Some(json!({ "sheet_id": node.sheet_id.as_str(), "idx": idx, "in_chain": in_chain, "row_h": row_h })),
                            enabled,
                            disabled_reason: None,
                            z_layer: ZLayer::Workspace,
                            ellipsized: elided,
                            full_label: elided.then_some(node.title.as_str()),
                        },
                    );
                }
            });
        });
    });
}

fn order_family_nodes(nodes: &[FamilyPaneNode]) -> Vec<(usize, &FamilyPaneNode)> {
    let mut upstream: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Upstream).collect();
    let anchors: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Anchor).collect();
    let mut downstream: Vec<&FamilyPaneNode> = nodes.iter().filter(|n| n.relation == FamilyRelation::Downstream).collect();
    upstream.sort_by(|a, b| b.hop_distance.cmp(&a.hop_distance).then(a.title.cmp(&b.title)));
    downstream
        .sort_by(|a, b| a.hop_distance.cmp(&b.hop_distance).then(section_rank(a.section).cmp(&section_rank(b.section))).then(a.title.cmp(&b.title)));

    let mut out = Vec::with_capacity(nodes.len());
    for n in upstream {
        out.push((0, n));
    }
    for n in anchors {
        out.push((0, n));
    }
    for n in downstream {
        out.push((n.hop_distance.clamp_or_lo(1, 3), n));
    }
    out
}

const fn section_rank(s: SheetSection) -> u8 {
    match s {
        SheetSection::Info => 0,
        SheetSection::Data => 1,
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
        let mut seen = BTreeSet::new();
        let mut srcs = Vec::new();
        push_unique_source_title(doc, &gs.spec.primary_source_sheet_id, &mut seen, &mut srcs);
        for s in &gs.spec.series {
            push_unique_source_title(doc, &s.source_sheet_id, &mut seen, &mut srcs);
        }
        return if srcs.is_empty() {
            format!("Graph ({kind_lbl}) • {} series", gs.spec.series.len())
        } else {
            format!("Graph ({kind_lbl}) • Sources ({}): {}", srcs.len(), srcs.join(", "))
        };
    }
    if let Some(ls) = doc.layout_sheet(sheet_id) {
        let mut seen = BTreeSet::new();
        let mut srcs = Vec::new();
        for item in &ls.spec.items {
            match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => push_unique_source_title(doc, graph_sheet_id, &mut seen, &mut srcs),
                LayoutItem::LiveTable { source_sheet_id, .. } => push_unique_source_title(doc, source_sheet_id, &mut seen, &mut srcs),
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {}
            }
        }
        return if srcs.is_empty() {
            format!("Page Layout • {} panels", ls.spec.items.len())
        } else {
            format!("Page Layout ({} panels) • Sources ({}): {}", ls.spec.items.len(), srcs.len(), srcs.join(", "))
        };
    }
    fallback_sub.map(str::trim).unwrap_or("").to_owned()
}

fn multi_dependency_badge(doc: &ProjectDocument, sheet_id: &SheetId) -> Option<String> {
    if let Some(g) = doc.graph_sheet(sheet_id)
        && g.spec.series.len() > 1
    {
        return Some(format!("{} sources", g.spec.series.len()));
    }
    if let Some(l) = doc.layout_sheet(sheet_id)
        && l.spec.items.len() > 1
    {
        return Some(format!("{} sources", l.spec.items.len()));
    }
    None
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
