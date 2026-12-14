//! Footer popovers and menus: sheet switcher, kind menu, upstream links, preview filter, zoom menu, and Quick-Stats details.

use curvebook_doc::{SheetId, SheetSection};
use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use egui::{Color32, Pos2, Rect, Stroke, Vec2};
use serde_json::json;

use super::StatusFooterEguiState;
use super::layout_fit::{emit_fit_zoom_toggle, emit_select_sheet_from_footer, resolve_kind_target_sheet};
use super::links::{LinkHealthSummary, non_blue_text_color};
use super::quick_stats::{QuickStatsSummary, format_compact_stat};
use crate::UiApp;
use crate::egui_shell::ui_kit::{ActionMenuAnchor, ActionMenuEntry, ActionMenuIcon, ActionMenuItem, ActionMenuSpec, action_menu_popup};
use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::i18n::tr_or_fallback;

#[derive(Default)]
pub(super) struct FooterAnchors {
    pub(super) kind_menu: Option<Rect>,
    pub(super) sheet: Option<Rect>,
    pub(super) link: Option<Rect>,
    pub(super) stats: Option<Rect>,
    pub(super) preview_filter: Option<Rect>,
    pub(super) zoom_menu: Option<Rect>,
}

pub(super) struct FooterPopoverData<'a> {
    pub(super) tokens: &'a Tokens,
    pub(super) anchors: &'a FooterAnchors,
    pub(super) focused_sheet_id: Option<&'a SheetId>,
    pub(super) link_summary: Option<&'a LinkHealthSummary>,
    pub(super) active_stats: Option<&'a QuickStatsSummary>,
    pub(super) gallery_open: bool,
    pub(super) fit_zoom_active: bool,
    pub(super) focused_secondary: bool,
}

#[derive(Debug, Clone, Copy)]
struct FooterKindDef {
    section: SheetSection,
    menu_item_id: &'static str,
    short_label: &'static str,
    full_label_key: &'static str,
}

const FOOTER_KIND_DEFS: [FooterKindDef; 5] = [
    FooterKindDef { section: SheetSection::Data, menu_item_id: "status.kind.menu.data", short_label: "Data", full_label_key: "nav.data_tables" },
    FooterKindDef { section: SheetSection::Info, menu_item_id: "status.kind.menu.info", short_label: "Info", full_label_key: "nav.info" },
    FooterKindDef {
        section: SheetSection::Analyses,
        menu_item_id: "status.kind.menu.results",
        short_label: "Results",
        full_label_key: "nav.results",
    },
    FooterKindDef { section: SheetSection::Graphs, menu_item_id: "status.kind.menu.graphs", short_label: "Graphs", full_label_key: "nav.graphs" },
    FooterKindDef { section: SheetSection::Layouts, menu_item_id: "status.kind.menu.layouts", short_label: "Layouts", full_label_key: "nav.layouts" },
];

const PREVIEW_FILTER_DEFS: [(CanvasPreviewFilter, &str, &str, &str); 5] = [
    (CanvasPreviewFilter::Normal, "normal", "status.preview_filter.item.normal", "Normal Vision"),
    (CanvasPreviewFilter::Deuteranopia, "deuteranopia", "status.preview_filter.item.deuteranopia", "Deuteranopia"),
    (CanvasPreviewFilter::Protanopia, "protanopia", "status.preview_filter.item.protanopia", "Protanopia"),
    (CanvasPreviewFilter::Tritanopia, "tritanopia", "status.preview_filter.item.tritanopia", "Tritanopia"),
    (CanvasPreviewFilter::GrayscalePrint, "grayscale", "status.preview_filter.item.grayscale", "Grayscale Print"),
];

const ZOOM_PRESET_PERCENTS: [u32; 6] = [50, 75, 100, 125, 150, 200];

pub(super) fn close_all_footer_popovers(state: &mut StatusFooterEguiState) {
    state.sheet_switcher_open = false;
    state.kind_menu_open = false;
    state.preview_filter_open = false;
    state.zoom_menu_open = false;
    state.link_popover_open = false;
    state.stats_popover_open = false;
}

fn show_stats_popover(ctx: &egui::Context, tokens: &Tokens, anchor: Rect, stats: &QuickStatsSummary) -> (Rect, bool) {
    let m = tokens.metrics;
    let viewport = ctx.content_rect();
    let safe = viewport.shrink(m.space_xs);
    let rows = [
        ("N", stats.n.to_string()),
        ("Selected", stats.selected_cells.to_string()),
        ("Excluded", stats.excluded_count.to_string()),
        ("Mean", stats.mean.map_or(String::from("—"), format_compact_stat)),
        ("SD", stats.sd.map_or(String::from("—"), format_compact_stat)),
        ("SEM", stats.sem.map_or(String::from("—"), format_compact_stat)),
        ("Median", stats.median.map_or(String::from("—"), format_compact_stat)),
        ("Range", stats.range.map_or(String::from("—"), format_compact_stat)),
        ("Min", stats.min.map_or(String::from("—"), format_compact_stat)),
        ("Max", stats.max.map_or(String::from("—"), format_compact_stat)),
        ("Sum", stats.sum.map_or(String::from("—"), format_compact_stat)),
    ];

    let font = egui::FontId::proportional(m.font_ui_small_pt);
    let measured_inner_w = ctx.fonts_mut(|f| {
        rows.iter()
            .map(|(k, v)| {
                let kw = f.layout_no_wrap((*k).to_owned(), font.clone(), tokens.text_muted).size().x.ceil();
                let vw = f.layout_no_wrap(v.clone(), font.clone(), tokens.text_primary).size().x.ceil();
                kw + m.space_xl + vw + m.space_md
            })
            .fold(0.0_f32, f32::max)
    });
    #[allow(clippy::cast_possible_truncation)]
    let margin_i8 = m.space_sm.round() as i8;
    let frame_pad = (f32::from(margin_i8) + m.stroke_thin_pt) * 2.0;
    let max_outer_w = (viewport.width() - m.space_xl).clamp_or_lo(120.0, 260.0);
    let min_outer_w = 176.0_f32.min(max_outer_w);
    let outer_w = (measured_inner_w + frame_pad).ceil().clamp_or_lo(min_outer_w, max_outer_w);
    let inner_w = (outer_w - frame_pad).max(96.0);
    let est_h = (rows.len() as f32) * 18.0 + frame_pad;
    let raw_x = anchor.left();
    let est_x = raw_x.clamp_or_lo(safe.left(), (safe.right() - outer_w).max(safe.left()));
    let est_y = (anchor.top() - m.space_xs).max(safe.top() + est_h);

    let area_resp = egui::Area::new(egui::Id::unique("egui_shell.footer.stats_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(est_x.round(), est_y.round()))
        .default_size(Vec2::new(outer_w, est_h))
        .fade_in(false)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .show(ctx, |ui| {
            let frame = egui::Frame::NONE
                .fill(tokens.surface_bg)
                .stroke(Stroke::new(m.stroke_thin_pt, tokens.border))
                .corner_radius(egui::CornerRadius::same(m.radius_lg))
                .inner_margin(egui::Margin::same(margin_i8));
            frame.show(ui, |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                for (k, v) in &rows {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(*k).size(m.font_ui_small_pt).color(tokens.text_muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(v.as_str()).size(m.font_ui_small_pt).strong().color(tokens.text_primary));
                        });
                    });
                }
            });
        });

    let popup_rect = area_resp.response.rect;
    let esc_dismiss = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape);
    let click_outside = ctx.input(|i| {
        i.pointer.primary_clicked()
            && i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()).is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p))
    });
    (popup_rect, esc_dismiss || click_outside)
}

pub(super) fn render_footer_popovers(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    data: FooterPopoverData<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    const GALLERY_DEFAULT_ZOOM_PT: f32 = 168.0;
    const GALLERY_MIN_ZOOM_PT: f32 = 120.0;
    const GALLERY_MAX_ZOOM_PT: f32 = 260.0;

    let tokens = data.tokens;
    let anchors = data.anchors;
    let doc = app.document();
    let gallery_open = data.gallery_open;

    if views.status_footer.kind_menu_open
        && let Some(anchor) = anchors.kind_menu
    {
        let active_section = if gallery_open { None } else { data.focused_sheet_id.and_then(|sid| doc.sheet_section(sid)) };
        let rows: Vec<(SheetSection, &'static str, String, Option<SheetId>, bool)> = FOOTER_KIND_DEFS
            .iter()
            .map(|&def| {
                let target = resolve_kind_target_sheet(doc, views, def.section);
                let lbl = tr_or_fallback(tokens.locale, def.full_label_key, def.short_label).to_owned();
                let selected = active_section == Some(def.section);
                (def.section, def.menu_item_id, lbl, target, selected)
            })
            .collect();
        let entries: Vec<ActionMenuEntry<'_>> = rows
            .iter()
            .map(|(_, wid, lbl, target, selected)| {
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(Some("sheet.select"))
                        .icon(Some(ActionMenuIcon::Check(*selected)))
                        .selected(*selected)
                        .enabled(target.is_some()),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.kind_menu"),
                "popup.status.kind_menu",
                "Sheet Kinds",
                ActionMenuAnchor::TriggerAbove(anchor),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some((_, _, _, Some(sid), _)) = rows.get(hit)
        {
            emit_select_sheet_from_footer(gallery_open, sid, intents);
            views.status_footer.kind_menu_open = false;
        } else if out.dismissed {
            views.status_footer.kind_menu_open = false;
        }
    } else {
        views.status_footer.kind_menu_open = false;
    }

    if views.status_footer.sheet_switcher_open
        && let Some(anchor) = anchors.sheet
    {
        enum SwitcherEntry {
            Header(&'static str),
            Sheet { sid: SheetId, wid: String, label: String, selected: bool },
        }
        let mut model_rows: Vec<SwitcherEntry> = Vec::new();
        let sections: [(&str, Vec<(SheetId, String)>); 5] = [
            (
                tr_or_fallback(tokens.locale, "nav.data_tables", "Data Tables"),
                doc.data_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect(),
            ),
            (tr_or_fallback(tokens.locale, "nav.info", "Info"), doc.info_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect()),
            (
                tr_or_fallback(tokens.locale, "nav.results", "Results"),
                doc.result_sheets.iter().map(|s| (s.id.clone(), s.title().to_owned())).collect(),
            ),
            (tr_or_fallback(tokens.locale, "nav.graphs", "Graphs"), doc.graph_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect()),
            (tr_or_fallback(tokens.locale, "nav.layouts", "Layouts"), doc.layout_sheets.iter().map(|s| (s.id.clone(), s.title.clone())).collect()),
        ];
        for (hdr, sheets) in sections {
            if sheets.is_empty() {
                continue;
            }
            model_rows.push(SwitcherEntry::Header(hdr));
            for (sid, title) in sheets {
                let selected = !gallery_open && data.focused_sheet_id == Some(&sid);
                let wid = format!("status.sheet_switcher.item.{}", sid.as_str());
                model_rows.push(SwitcherEntry::Sheet { sid, wid, label: title, selected });
            }
        }
        let entries: Vec<ActionMenuEntry<'_>> = model_rows
            .iter()
            .map(|row| match row {
                SwitcherEntry::Header(hdr) => ActionMenuEntry::Header(hdr),
                SwitcherEntry::Sheet { wid, label, selected, .. } => ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, label)
                        .command_id(Some("sheet.select"))
                        .icon(Some(ActionMenuIcon::Check(*selected)))
                        .selected(*selected),
                ),
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.sheet_switcher"),
                "popup.status.sheet_switcher",
                "Switch Sheet",
                ActionMenuAnchor::TriggerAbove(anchor),
            )
            .max_height(360.0),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(SwitcherEntry::Sheet { sid, .. }) = model_rows.get(hit)
        {
            emit_select_sheet_from_footer(gallery_open, sid, intents);
            views.status_footer.sheet_switcher_open = false;
        } else if out.dismissed {
            views.status_footer.sheet_switcher_open = false;
        }
    } else {
        views.status_footer.sheet_switcher_open = false;
    }

    if views.status_footer.link_popover_open
        && let Some(anchor) = anchors.link
        && let Some(link_info) = data.link_summary
    {
        let link_rows: Vec<(String, String, Option<SheetId>, Color32)> = link_info
            .upstream_links
            .iter()
            .enumerate()
            .map(|(idx, (name, st, up_id, clr))| (format!("status.link_indicator.item.{idx}"), format!("{name} ({st})"), up_id.clone(), *clr))
            .collect();
        let entries: Vec<ActionMenuEntry<'_>> = link_rows
            .iter()
            .map(|(wid, lbl, up_id, clr)| {
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(up_id.as_ref().map(|_| "sheet.select"))
                        .text_color(non_blue_text_color(*clr, tokens)),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.link_popover"),
                "popup.status.link_indicator",
                "Upstream Links",
                ActionMenuAnchor::TriggerAbove(anchor),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some((_, _, up_id, _)) = link_rows.get(hit)
        {
            if let Some(sid) = up_id {
                intents.push_engine("sheet.select", json!({ "sheet_id": sid.as_str() }));
            }
            views.status_footer.link_popover_open = false;
        } else if out.dismissed {
            views.status_footer.link_popover_open = false;
        }
    } else {
        views.status_footer.link_popover_open = false;
    }

    if views.status_footer.preview_filter_open
        && let Some(anchor) = anchors.preview_filter
    {
        let entries: Vec<ActionMenuEntry<'_>> = PREVIEW_FILTER_DEFS
            .iter()
            .map(|&(filter, _, wid, lbl)| {
                let selected = app.preview_filter == filter;
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(Some("ui.previewFilter.set"))
                        .icon(Some(ActionMenuIcon::Check(selected)))
                        .selected(selected),
                )
            })
            .collect();
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.preview_filter"),
                "popup.status.preview_filter",
                "Color Vision Preview",
                ActionMenuAnchor::TriggerAbove(anchor),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(&(_, slug, ..)) = PREVIEW_FILTER_DEFS.get(hit)
        {
            intents.push_ui("ui.previewFilter.set", json!({ "filter": slug }));
            views.status_footer.preview_filter_open = false;
        } else if out.dismissed {
            views.status_footer.preview_filter_open = false;
        }
    } else {
        views.status_footer.preview_filter_open = false;
    }

    if views.status_footer.zoom_menu_open
        && let Some(anchor) = anchors.zoom_menu
    {
        let current_pct = if gallery_open {
            f64::from((views.center_stage.gallery_zoom_pt / GALLERY_DEFAULT_ZOOM_PT) * 100.0)
        } else {
            let focused_view = if data.focused_secondary { &views.center_stage.secondary_canvas_view } else { &views.canvas_view };
            f64::from(focused_view.last_effective_scale.max(0.05)) * 100.0
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let gallery_min_pct = ((GALLERY_MIN_ZOOM_PT / GALLERY_DEFAULT_ZOOM_PT) * 100.0).ceil() as u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let gallery_max_pct = ((GALLERY_MAX_ZOOM_PT / GALLERY_DEFAULT_ZOOM_PT) * 100.0).floor() as u32;
        let zoom_rows: Vec<(Option<u32>, String, String)> = ZOOM_PRESET_PERCENTS
            .iter()
            .copied()
            .filter(|&pct| !gallery_open || (pct >= gallery_min_pct && pct <= gallery_max_pct))
            .map(|pct| (Some(pct), format!("status.zoom.menu.{pct}"), format!("{pct}%")))
            .collect();
        let mut entries: Vec<ActionMenuEntry<'_>> = Vec::with_capacity(zoom_rows.len() + 2);
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("status.zoom.menu.fit", tr_or_fallback(&app.locale, "status.zoom.fit", "Fit"))
                .command_id((!gallery_open).then_some("ui.zoom.fitSheet"))
                .icon(Some(ActionMenuIcon::Check(data.fit_zoom_active && !gallery_open)))
                .selected(data.fit_zoom_active && !gallery_open),
        ));
        entries.push(ActionMenuEntry::Separator);
        for (_, wid, lbl) in &zoom_rows {
            let pct_match =
                (!data.fit_zoom_active || gallery_open) && lbl.trim_end_matches('%').parse::<f64>().is_ok_and(|p| (current_pct - p).abs() < 1.0);
            entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item(wid, lbl).icon(Some(ActionMenuIcon::Check(pct_match))).selected(pct_match)));
        }
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                egui::Id::unique("egui_shell.footer.zoom_menu"),
                "popup.status.zoom_menu",
                "Zoom",
                ActionMenuAnchor::TriggerAbove(anchor),
            ),
            &entries,
        );
        if let Some(hit) = out.clicked_entry {
            if hit == 0 {
                emit_fit_zoom_toggle(app, views, gallery_open, false, data.focused_secondary, intents);
            } else if let Some((Some(pct), ..)) = hit.checked_sub(2).and_then(|idx| zoom_rows.get(idx)) {
                if gallery_open {
                    views.center_stage.gallery_zoom_pt =
                        (GALLERY_DEFAULT_ZOOM_PT * (*pct as f32 / 100.0)).clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
                } else {
                    intents.push(UiIntent::SetCanvasZoom { zoom: (f64::from(*pct) / 100.0).clamp_or_lo(0.1, 8.0) });
                }
            }
            views.status_footer.zoom_menu_open = false;
        } else if out.dismissed {
            views.status_footer.zoom_menu_open = false;
        }
    } else {
        views.status_footer.zoom_menu_open = false;
    }

    if views.status_footer.stats_popover_open
        && let Some(anchor) = anchors.stats
        && let Some(stats) = data.active_stats
    {
        let (_, dismissed) = show_stats_popover(ui.ctx(), tokens, anchor, stats);
        if dismissed {
            views.status_footer.stats_popover_open = false;
        }
    } else {
        views.status_footer.stats_popover_open = false;
    }
}
