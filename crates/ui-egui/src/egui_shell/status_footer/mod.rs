//! Native `egui` `26 pt` Status & Telemetry Footer (`docs/implementation/gui-layout-spec.md` §7, `R31.4`).
//!
//! Renders the 11-slot navigation & telemetry bar: Navigator toggle, Back/Forward history,
//! Gallery toggle, five per-kind MRU sheet buttons (`Data`, `Info`, `Results`, `Graphs`, `Layouts`),
//! permanent Sheet selector dropdown, [`curvebook_doc::LinkedDataRegion`] provenance indicator, `< 0.5 ms` cached
//! selection Quick-Stats or live canvas cursor `(X, Y)` coordinates, Color-Vision/Print preview filter,
//! `ChartScene`/`LayoutScene`-only Rulers toggle, Zoom (`−`, `Fit`/percentage menu, `+`), and
//! Inspector toggle, with a deterministic width-collapse cascade down to `640 pt`.

mod layout_fit;
pub(crate) mod links;
mod notices;
mod perf_hud;
mod popovers;
mod quick_stats;
mod widgets;

use curvebook_doc::{CellCoord, SheetId, SheetSection};
use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use egui::{Rect, Stroke};
use serde_json::json;

use self::layout_fit::{
    FooterCollapseInputs, FooterNavLayout, FooterTrailingFlags, center_stage_cursor_coords, doc_has_any_sheet, emit_fit_zoom_toggle, footer_ui_scale,
    measure_preview_label_eff_w, preview_filter_short_label, required_footer_eff_w, solve_footer_collapse_state, trailing_controls_budget_pt,
};
use self::links::{non_blue_text_color, summarize_sheet_links};
use self::popovers::{FooterAnchors, FooterPopoverData, close_all_footer_popovers, render_footer_popovers};
use self::widgets::{FooterChipSpec, FooterSummarySpec, draw_footer_chip, draw_footer_divider, draw_footer_summary_label};
use crate::UiApp;
use crate::egui_shell::canvas_view::CanvasHoverReadout;
use crate::egui_shell::icons::IconId;
use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, PendingUiIntents, ResponsiveShellLayout, Tokens, UiIntent, doc_sheet_title};
use crate::i18n::{is_rtl_locale, tr, tr_or_fallback};

pub use self::layout_fit::{FooterCollapseState, PreviewFilterCollapse, QuickStatsVerbosity};
pub use self::notices::{MAX_TOOLTIP_HISTORY_LINES, format_notice_history_tooltip, format_recent_notices_copy_text};
pub use self::perf_hud::{PerfTelemetryState, perf_hud_env_enabled};
pub use self::quick_stats::{
    QUICK_STATS_CELL_CAP, QuickStatsCache, QuickStatsSummary, compute_cached_quick_stats, compute_cached_quick_stats_for_sheet,
};

/// Persistent UI state for Footer popups (sheet switcher, preview filter, zoom menu,
/// link details, stats details) and pre-Fit manual zoom restoration (`R27.8`, `I3.5`, `R31.4`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatusFooterEguiState {
    pub sheet_switcher_open: bool,
    pub preview_filter_open: bool,
    pub zoom_menu_open: bool,
    pub link_popover_open: bool,
    pub stats_popover_open: bool,
    pub pre_fit_zoom: Option<f64>,
    pub secondary_pre_fit_zoom: Option<f64>,
    pub show_perf_telemetry: bool,
    pub perf_hud: PerfTelemetryState,
}

/// Input context bundle for [`render_status_footer`] (`<= 7` function arguments).
#[derive(Debug, Clone, Copy)]
pub struct StatusFooterContext<'a> {
    pub tokens: &'a Tokens,
    pub layout: ResponsiveShellLayout,
    pub history_can_back: bool,
    pub history_can_forward: bool,
    pub focused_sheet_id: Option<&'a SheetId>,
    pub hover_readout: Option<&'a CanvasHoverReadout>,
    pub enabled: bool,
}

/// Per-frame geometry & telemetry report emitted by [`render_status_footer`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatusFooterFrameReport {
    pub footer_rect_pt: Option<egui::Rect>,
    pub quick_stats_shown: bool,
    pub cursor_readout_shown: bool,
    pub zoom_controls_visible: bool,
    pub rulers_toggle_visible: bool,
    pub link_indicator_shown: bool,
    pub computed_quick_stats: Option<QuickStatsSummary>,
    pub collapse_state: FooterCollapseState,
}

fn render_footer_navigation_cluster(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: StatusFooterContext<'_>,
    nav_layout: FooterNavLayout,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> Option<Rect> {
    let FooterNavLayout { collapse, extra_eff_w, middle_empty } = nav_layout;
    let doc = app.document();
    let locale = &ctx_in.tokens.locale;
    let is_rtl = is_rtl_locale(locale);
    let gallery_open = app.nav.gallery.open;
    let is_welcome = (app.nav.welcome.open || views.launcher_open || ctx_in.focused_sheet_id.is_none()) && !gallery_open;

    // 1. Back, Forward history buttons
    let back_tip = tr(locale, "status.history.back");
    let no_back_reason = tr(locale, "status.history.no_back");
    let back_resp = draw_footer_chip(
        ui,
        ctx_in.tokens,
        FooterChipSpec {
            label: "",
            icon: Some(if is_rtl { IconId::CaretRight } else { IconId::CaretLeft }),
            a11y_label: Some(back_tip),
            tooltip: back_tip,
            max_w: 24.0,
            min_w: 24.0,
            monospace: false,
            selected: false,
            enabled: ctx_in.enabled && ctx_in.history_can_back,
            accent_override: None,
            widget_id: "status.history.back",
            role: "button",
            command_id: None,
            disabled_reason: (!ctx_in.history_can_back).then_some(no_back_reason),
        },
        meta,
    );
    if back_resp.clicked() {
        intents.push(UiIntent::HistoryBack);
    }

    let fwd_tip = tr(locale, "status.history.forward");
    let no_fwd_reason = tr(locale, "status.history.no_forward");
    let fwd_resp = draw_footer_chip(
        ui,
        ctx_in.tokens,
        FooterChipSpec {
            label: "",
            icon: Some(if is_rtl { IconId::CaretLeft } else { IconId::CaretRight }),
            a11y_label: Some(fwd_tip),
            tooltip: fwd_tip,
            max_w: 24.0,
            min_w: 24.0,
            monospace: false,
            selected: false,
            enabled: ctx_in.enabled && ctx_in.history_can_forward,
            accent_override: None,
            widget_id: "status.history.forward",
            role: "button",
            command_id: None,
            disabled_reason: (!ctx_in.history_can_forward).then_some(no_fwd_reason),
        },
        meta,
    );
    if fwd_resp.clicked() {
        intents.push(UiIntent::HistoryForward);
    }

    // 3. Gallery toggle (`ui.gallery.toggle`)
    if !collapse.hide_gallery {
        let gal_tip = tr_or_fallback(locale, "cmd.ui.gallery.toggle", "Sheet Gallery");
        if draw_footer_chip(
            ui,
            ctx_in.tokens,
            FooterChipSpec {
                label: "",
                icon: Some(IconId::SquaresFour),
                a11y_label: Some(gal_tip),
                tooltip: gal_tip,
                max_w: 24.0,
                min_w: 24.0,
                monospace: false,
                selected: gallery_open,
                enabled: ctx_in.enabled,
                accent_override: None,
                widget_id: "status.gallery",
                role: "button",
                command_id: Some("ui.gallery.toggle"),
                disabled_reason: None,
            },
            meta,
        )
        .clicked()
        {
            intents.push_ui("ui.gallery.toggle", json!({}));
        }
    }

    // 4. Permanent Sheet selector dropdown (always shown)
    draw_footer_divider(ui, ctx_in.tokens);
    let active_label = if gallery_open {
        format!("{} ▾", tr_or_fallback(locale, "w5.gallery.status_prefix", "Gallery"))
    } else if is_welcome {
        format!("{} ▾", tr(locale, "status.welcome"))
    } else if let Some(sid) = ctx_in.focused_sheet_id {
        let title = doc_sheet_title(doc, sid).unwrap_or_else(|| sid.as_str());
        format!("{title} ▾")
    } else {
        format!("{} ▾", tr(locale, "status.sheets"))
    };
    let (switcher_min_w, switcher_max_w) = if collapse.ultra_narrow {
        (44.0, 58.0)
    } else if collapse.truncate_sheet_selector {
        (60.0, 72.0)
    } else if middle_empty {
        (84.0, (140.0 + extra_eff_w * 0.85).min(480.0))
    } else {
        (84.0, (140.0 + extra_eff_w * 0.50).min(320.0))
    };
    let any_sheet = doc_has_any_sheet(doc);
    let switch_tip = tr(locale, "status.switch_sheet_tip");
    let no_sheets_reason = tr(locale, "status.no_sheets_disabled");
    let sw_resp = draw_footer_chip(
        ui,
        ctx_in.tokens,
        FooterChipSpec {
            label: &active_label,
            icon: None,
            a11y_label: None,
            tooltip: switch_tip,
            max_w: switcher_max_w,
            min_w: switcher_min_w,
            monospace: false,
            selected: views.status_footer.sheet_switcher_open,
            enabled: ctx_in.enabled && any_sheet,
            accent_override: None,
            widget_id: "status.sheet_switcher",
            role: "button",
            command_id: Some("sheet.select"),
            disabled_reason: (!any_sheet).then_some(no_sheets_reason),
        },
        meta,
    );
    let sheet_anchor = Some(sw_resp.rect);
    if sw_resp.clicked() {
        let next = !views.status_footer.sheet_switcher_open;
        close_all_footer_popovers(&mut views.status_footer);
        views.status_footer.sheet_switcher_open = next;
    }

    sheet_anchor
}

#[derive(Clone, Copy)]
struct FooterCenterSpec {
    budget: f32,
    verbosity: QuickStatsVerbosity,
}

fn render_footer_center_readout(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: StatusFooterContext<'_>,
    center: FooterCenterSpec,
    meta: &mut FrameInspectMeta,
    report: &mut StatusFooterFrameReport,
) -> (Option<Rect>, Option<QuickStatsSummary>) {
    let center_budget = center.budget;
    let verbosity = center.verbosity;
    let doc = app.document();
    let locale = &ctx_in.tokens.locale;
    let gallery_open = app.nav.gallery.open;
    let active_section = ctx_in.focused_sheet_id.and_then(|sid| doc.sheet_section(sid));
    let is_welcome = (app.nav.welcome.open || views.launcher_open || ctx_in.focused_sheet_id.is_none()) && !gallery_open;
    let is_graph_or_layout = !gallery_open && !is_welcome && matches!(active_section, Some(SheetSection::Graphs | SheetSection::Layouts));

    if is_graph_or_layout {
        let cursor_pt =
            if app.canvas_dialogs.rulers_visible { center_stage_cursor_coords(ui, app, views, ctx_in.layout, ctx_in.focused_sheet_id) } else { None };
        let mut readout_parts = Vec::with_capacity(2);
        if let Some(hr) = ctx_in.hover_readout {
            let base = if hr.value_summary.is_empty() { hr.label.clone() } else { format!("{}: {}", hr.label, hr.value_summary) };
            readout_parts.push(base);
        }
        if let Some((cx, cy)) = cursor_pt {
            readout_parts.push(format!("X: {cx:.1}, Y: {cy:.1} pt"));
        }
        let has_live_readout = !readout_parts.is_empty();
        let summary_text = if has_live_readout {
            report.cursor_readout_shown = true;
            readout_parts.join("  •  ")
        } else if app.canvas_dialogs.rulers_visible
            && let Some([w_pt, h_pt]) = crate::egui_shell::canvas_view::focused_canvas_view(app, views).last_scene_size_pt
        {
            let focused_view = crate::egui_shell::canvas_view::focused_canvas_view(app, views);
            let fit_tag =
                if focused_view.fit_zoom_active { tr_or_fallback(locale, "status.zoom.fit", "Fit") } else { tr(locale, "status.zoom.manual") };
            format!("{w_pt:.0} × {h_pt:.0} pt · {fit_tag}")
        } else {
            String::new()
        };
        draw_footer_summary_label(
            ui,
            ctx_in.tokens,
            FooterSummarySpec {
                text: &summary_text,
                tooltip: &summary_text,
                min_w: center_budget,
                max_w: center_budget,
                aligned_numerals: has_live_readout,
                clickable: false,
                enabled: ctx_in.enabled,
                widget_id: "status.summary",
            },
            meta,
        );
        return (None, None);
    }

    if !gallery_open
        && !is_welcome
        && ctx_in
            .focused_sheet_id
            .is_some_and(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some_and(|r| r.analyzable_data.is_some()))
    {
        let stats = compute_cached_quick_stats_for_sheet(app, ctx_in.focused_sheet_id, &mut views.quick_stats_cache).clone();
        report.quick_stats_shown = stats.n > 0 || stats.selected_cells > 0;
        let full_text = stats.format_telemetry_with_preset(locale, &app.locale_preset);
        let mut text = match verbosity {
            QuickStatsVerbosity::Full => full_text.clone(),
            QuickStatsVerbosity::Medium => stats.format_medium_telemetry_with_preset(locale, &app.locale_preset),
            QuickStatsVerbosity::Minimal => stats.format_minimal_telemetry(locale),
        };
        let active_ds =
            ctx_in.focused_sheet_id.and_then(|sid| doc.data_sheet(sid).or_else(|| doc.result_sheet(sid).and_then(|r| r.analyzable_data.as_ref())));
        let mut full_tooltip = full_text;
        if let Some(ds) = active_ds
            && let Some(active_coord) = app.grid.active_cell_for_sheet(&ds.id)
            && let Some(well) = ds.plate_well_origin(CellCoord::from(active_coord))
        {
            let prefix = tr_or_fallback(locale, "grid.tooltip.source_well", "Source well");
            full_tooltip = format!("{full_tooltip}  ·  {prefix}: {well}");
            if verbosity == QuickStatsVerbosity::Full {
                text = full_tooltip.clone();
            }
        }
        report.computed_quick_stats = Some(stats.clone());
        let resp = draw_footer_summary_label(
            ui,
            ctx_in.tokens,
            FooterSummarySpec {
                text: &text,
                tooltip: &full_tooltip,
                min_w: center_budget,
                max_w: center_budget,
                aligned_numerals: true,
                clickable: true,
                enabled: ctx_in.enabled,
                widget_id: "status.summary",
            },
            meta,
        );
        if resp.clicked() && ctx_in.enabled {
            let next = !views.status_footer.stats_popover_open;
            close_all_footer_popovers(&mut views.status_footer);
            views.status_footer.stats_popover_open = next;
            if !next {
                crate::egui_shell::ui_kit::clear_popover_opener(ui.ctx(), egui::Id::unique("egui_shell.footer.stats_popover"));
            }
        }
        return (Some(resp.rect), Some(stats));
    }

    let status_text = if gallery_open {
        let shown = app.nav.gallery.cards.len();
        let selected = app.nav.gallery.selected_ids.len();
        let prefix = tr_or_fallback(locale, "w5.gallery.status_prefix", "Gallery");
        let shown_lbl = crate::i18n::tr(locale, "status.gallery.shown");
        if selected > 0 {
            let selected_lbl = crate::i18n::tr(locale, "status.gallery.selected");
            format!("{prefix} · {shown_lbl}: {shown} · {selected_lbl}: {selected}")
        } else {
            format!("{prefix} · {shown_lbl}: {shown}")
        }
    } else if is_welcome {
        tr(locale, "status.welcome_hub").to_owned()
    } else if ctx_in.focused_sheet_id.is_some() {
        // The active sheet title is already displayed in `status.sheet_switcher`; avoid
        // duplicating it in the center telemetry slot on Result/Info sheets.
        String::new()
    } else {
        String::from(tr_or_fallback(locale, "w6.view.status.ready", "Ready"))
    };
    draw_footer_summary_label(
        ui,
        ctx_in.tokens,
        FooterSummarySpec {
            text: &status_text,
            tooltip: &status_text,
            min_w: center_budget,
            max_w: center_budget,
            aligned_numerals: false,
            clickable: false,
            enabled: ctx_in.enabled,
            widget_id: "status.summary",
        },
        meta,
    );
    (None, None)
}

fn render_footer_trailing_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: StatusFooterContext<'_>,
    flags: FooterTrailingFlags,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> (Option<Rect>, Option<Rect>) {
    const GALLERY_DEFAULT_ZOOM_PT: f32 = 168.0;
    const GALLERY_MIN_ZOOM_PT: f32 = 120.0;
    const GALLERY_MAX_ZOOM_PT: f32 = 260.0;
    const GALLERY_STEP_PT: f32 = 20.0;

    let mut preview_anchor = None;
    let mut zoom_anchor = None;

    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0 * footer_ui_scale(ctx_in.tokens);

        // Zoom (`−`, percentage menu, `+`, `Fit` — graph and layout / gallery only; NO slider)
        // Rendered in right_to_left order: `Fit`, `+`, `% menu`, `−` => visual left-to-right: `−`, `% menu`, `+`, `Fit`.
        if flags.show_zoom && flags.gallery_open {
            let cur_w = views.center_stage.gallery_zoom_pt.clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
            ui.add_space(4.0);
            if !flags.collapse.ultra_narrow
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: tr_or_fallback(&app.locale, "status.zoom.fit", "Fit"),
                        icon: None,
                        a11y_label: None,
                        tooltip: tr_or_fallback(&app.locale, "status.gallery.zoom_fit.tip", "Fit gallery cards to stage width"),
                        max_w: 84.0,
                        min_w: 36.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled,
                        accent_override: None,
                        widget_id: "status.zoom.fit",
                        role: "button",
                        command_id: None,
                        disabled_reason: None,
                    },
                    meta,
                )
                .clicked()
            {
                emit_fit_zoom_toggle(app, views, true, false, flags.focused_secondary, intents);
            }

            if !flags.collapse.zoom_menu_only
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: "",
                        icon: Some(IconId::Plus),
                        a11y_label: Some(tr(&app.locale, "status.gallery.zoom_in")),
                        tooltip: tr(&app.locale, "status.gallery.zoom_in"),
                        max_w: 24.0,
                        min_w: 24.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled && cur_w < GALLERY_MAX_ZOOM_PT - 0.5,
                        accent_override: None,
                        widget_id: "status.zoom.in",
                        role: "button",
                        command_id: None,
                        disabled_reason: (cur_w >= GALLERY_MAX_ZOOM_PT - 0.5).then(|| tr(&app.locale, "status.gallery.zoom_max_reason")),
                    },
                    meta,
                )
                .clicked()
            {
                views.center_stage.gallery_zoom_pt = (cur_w + GALLERY_STEP_PT).clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
            }

            let zpct = format!("{:.0}%", (cur_w / GALLERY_DEFAULT_ZOOM_PT) * 100.0);
            let zm_resp = draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: &zpct,
                    icon: None,
                    a11y_label: None,
                    tooltip: tr(&app.locale, "status.gallery.zoom_menu_tip"),
                    max_w: 48.0,
                    min_w: 48.0,
                    monospace: true,
                    selected: views.status_footer.zoom_menu_open,
                    enabled: ctx_in.enabled,
                    accent_override: None,
                    widget_id: "status.zoom.reset",
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
                meta,
            );
            zoom_anchor = Some(zm_resp.rect);
            if zm_resp.clicked() {
                let next = !views.status_footer.zoom_menu_open;
                close_all_footer_popovers(&mut views.status_footer);
                views.status_footer.zoom_menu_open = next;
            }

            if !flags.collapse.zoom_menu_only
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: "",
                        icon: Some(IconId::Minus),
                        a11y_label: Some(tr(&app.locale, "status.gallery.zoom_out")),
                        tooltip: tr(&app.locale, "status.gallery.zoom_out"),
                        max_w: 24.0,
                        min_w: 24.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled && cur_w > GALLERY_MIN_ZOOM_PT + 0.5,
                        accent_override: None,
                        widget_id: "status.zoom.out",
                        role: "button",
                        command_id: None,
                        disabled_reason: (cur_w <= GALLERY_MIN_ZOOM_PT + 0.5).then(|| tr(&app.locale, "status.gallery.zoom_min_reason")),
                    },
                    meta,
                )
                .clicked()
            {
                views.center_stage.gallery_zoom_pt = (cur_w - GALLERY_STEP_PT).clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
            }
        } else if flags.show_zoom {
            let focused_view = if flags.focused_secondary { &views.center_stage.secondary_canvas_view } else { &views.canvas_view };
            let zoom = focused_view.manual_zoom;
            let eff_scale = f64::from(focused_view.last_effective_scale.max(0.05));

            ui.add_space(4.0);
            if !flags.collapse.ultra_narrow
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: tr(&app.locale, "status.zoom.fit"),
                        icon: None,
                        a11y_label: None,
                        tooltip: tr(&app.locale, "status.zoom.fit_tooltip"),
                        max_w: 84.0,
                        min_w: 36.0,
                        monospace: false,
                        selected: flags.fit_zoom_active,
                        enabled: ctx_in.enabled,
                        accent_override: None,
                        widget_id: "status.zoom.fit",
                        role: "button",
                        command_id: Some("ui.zoom.fitSheet"),
                        disabled_reason: None,
                    },
                    meta,
                )
                .clicked()
            {
                emit_fit_zoom_toggle(app, views, false, flags.fit_zoom_active, flags.focused_secondary, intents);
            }

            if !flags.collapse.zoom_menu_only
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: "",
                        icon: Some(IconId::Plus),
                        a11y_label: Some(tr(&app.locale, "status.zoom.in")),
                        tooltip: tr(&app.locale, "status.zoom.in"),
                        max_w: 24.0,
                        min_w: 24.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled && zoom < 7.99,
                        accent_override: None,
                        widget_id: "status.zoom.in",
                        role: "button",
                        command_id: None,
                        disabled_reason: (zoom >= 7.99).then(|| tr(&app.locale, "status.zoom.max_reason")),
                    },
                    meta,
                )
                .clicked()
            {
                intents.push(UiIntent::SetCanvasZoom { zoom: (zoom * 1.25).clamp_or_lo(0.1, 8.0) });
            }

            let zpct = format!("{:.0}%", eff_scale * 100.0);
            let zm_resp = draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: &zpct,
                    icon: None,
                    a11y_label: None,
                    tooltip: tr(&app.locale, "status.zoom.menu_tip"),
                    max_w: 48.0,
                    min_w: 48.0,
                    monospace: true,
                    selected: views.status_footer.zoom_menu_open,
                    enabled: ctx_in.enabled,
                    accent_override: None,
                    widget_id: "status.zoom.reset",
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
                meta,
            );
            zoom_anchor = Some(zm_resp.rect);
            if zm_resp.clicked() {
                let next = !views.status_footer.zoom_menu_open;
                close_all_footer_popovers(&mut views.status_footer);
                views.status_footer.zoom_menu_open = next;
            }

            if !flags.collapse.zoom_menu_only
                && draw_footer_chip(
                    ui,
                    ctx_in.tokens,
                    FooterChipSpec {
                        label: "",
                        icon: Some(IconId::Minus),
                        a11y_label: Some(tr(&app.locale, "status.zoom.out")),
                        tooltip: tr(&app.locale, "status.zoom.out"),
                        max_w: 24.0,
                        min_w: 24.0,
                        monospace: false,
                        selected: false,
                        enabled: ctx_in.enabled && zoom > 0.11,
                        accent_override: None,
                        widget_id: "status.zoom.out",
                        role: "button",
                        command_id: None,
                        disabled_reason: (zoom <= 0.11).then(|| tr(&app.locale, "status.zoom.min_reason")),
                    },
                    meta,
                )
                .clicked()
            {
                intents.push(UiIntent::SetCanvasZoom { zoom: (zoom * 0.8).clamp_or_lo(0.1, 8.0) });
            }
        }

        let has_view_toggles =
            (flags.show_rulers && !flags.collapse.hide_rulers) || !matches!(flags.collapse.preview_filter, PreviewFilterCollapse::Hidden);
        if flags.show_zoom && has_view_toggles {
            draw_footer_divider(ui, ctx_in.tokens);
        }

        // 9. Rulers toggle (`ui.rulers.toggle`, graph and layout only)
        if flags.show_rulers && !flags.collapse.hide_rulers {
            let rulers_on = app.canvas_dialogs.rulers_visible;
            let rulers_lbl = tr(&app.locale, "toolbar.rulers");
            if draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: rulers_lbl,
                    icon: Some(IconId::Ruler),
                    a11y_label: Some(rulers_lbl),
                    tooltip: tr(&app.locale, "status.rulers.tip"),
                    max_w: 88.0,
                    min_w: 26.0,
                    monospace: false,
                    selected: rulers_on,
                    enabled: ctx_in.enabled,
                    accent_override: None,
                    widget_id: "status.rulers",
                    role: "button",
                    command_id: Some("ui.rulers.toggle"),
                    disabled_reason: None,
                },
                meta,
            )
            .clicked()
            {
                intents.push_ui("ui.rulers.toggle", json!({}));
            }
        }

        // 8. Preview filter (`ui.previewFilter.set` — shown only while a non-Normal simulation filter is active, per #49)
        let show_active_preview = app.preview_filter != CanvasPreviewFilter::Normal || views.status_footer.preview_filter_open;
        if show_active_preview && flags.collapse.preview_filter != PreviewFilterCollapse::Hidden {
            let filter = app.preview_filter;
            let short_lbl = preview_filter_short_label(filter);
            let is_icon_only = flags.collapse.preview_filter == PreviewFilterCollapse::IconOnly;
            let lbl = if is_icon_only { "" } else { short_lbl };
            let tip = tr(&app.locale, "status.preview_filter.tip").replace("{label}", short_lbl);
            let pf_resp = draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: lbl,
                    icon: Some(IconId::Palette),
                    a11y_label: is_icon_only.then_some(tip.as_str()),
                    tooltip: &tip,
                    max_w: if is_icon_only { 24.0 } else { 108.0 },
                    min_w: if is_icon_only { 24.0 } else { 56.0 },
                    monospace: false,
                    selected: filter != CanvasPreviewFilter::Normal || views.status_footer.preview_filter_open,
                    enabled: ctx_in.enabled,
                    accent_override: None,
                    widget_id: "status.preview_filter",
                    role: "button",
                    command_id: Some("ui.previewFilter.set"),
                    disabled_reason: None,
                },
                meta,
            );
            preview_anchor = Some(pf_resp.rect);
            if pf_resp.clicked() {
                let next = !views.status_footer.preview_filter_open;
                close_all_footer_popovers(&mut views.status_footer);
                views.status_footer.preview_filter_open = next;
            }
        }

        if flags.show_perf_telemetry && !flags.collapse.hide_perf_telemetry {
            let last_render_ms = crate::egui_shell::canvas_view::canvas_async_worker_stats(ui.ctx()).map(|st| st.last_render_ms);
            let perf_label = views.status_footer.perf_hud.format_readout(last_render_ms);
            let _ = draw_footer_chip(
                ui,
                ctx_in.tokens,
                FooterChipSpec {
                    label: &perf_label,
                    icon: None,
                    a11y_label: Some(&perf_label),
                    tooltip: tr(&app.locale, "status.perf_hud.tip"),
                    max_w: 248.0,
                    min_w: 160.0,
                    monospace: true,
                    selected: false,
                    enabled: ctx_in.enabled,
                    accent_override: Some(ctx_in.tokens.text_muted),
                    widget_id: "status.perf_telemetry",
                    role: "text",
                    command_id: None,
                    disabled_reason: None,
                },
                meta,
            );
        }
    });

    (preview_anchor, zoom_anchor)
}

/// Render the `26 pt` bottom Status & Telemetry Footer.
pub fn render_status_footer(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    ctx_in: StatusFooterContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> StatusFooterFrameReport {
    let mut report = StatusFooterFrameReport::default();
    if ctx_in.layout.status_bar_h_pt <= 0.5 {
        return report;
    }

    let doc = app.document();
    if let Some(sid) = ctx_in.focused_sheet_id {
        views.record_kind_mru(doc, sid);
    }

    let gallery_open = app.nav.gallery.open;
    let is_welcome = (app.nav.welcome.open || views.launcher_open || ctx_in.focused_sheet_id.is_none()) && !gallery_open;
    let active_section = ctx_in.focused_sheet_id.and_then(|sid| doc.sheet_section(sid));
    let is_graph_or_layout = !gallery_open && !is_welcome && matches!(active_section, Some(SheetSection::Graphs | SheetSection::Layouts));
    let show_zoom = gallery_open || is_graph_or_layout;
    let show_rulers = is_graph_or_layout;
    let has_quick_stats = !gallery_open
        && !is_welcome
        && ctx_in
            .focused_sheet_id
            .is_some_and(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some_and(|r| r.analyzable_data.is_some()));
    let link_summary = if !gallery_open { summarize_sheet_links(app, ctx_in.focused_sheet_id, ctx_in.tokens) } else { None };
    let has_link = link_summary.is_some();

    report.zoom_controls_visible = show_zoom;
    report.rulers_toggle_visible = show_rulers;

    let footer_frame = egui::Frame::NONE.fill(ctx_in.tokens.surface_backdrop).inner_margin(egui::Margin::symmetric(6, 1));

    let resp = egui::Panel::bottom("egui_shell.status_footer")
        .exact_size(ctx_in.layout.status_bar_h_pt.max(26.0))
        .frame(footer_frame)
        .show(ui, |ui| {
            let seam_y = ui.max_rect().top();
            let seam_left = ui.max_rect().left() - 6.0;
            let seam_right = ui.max_rect().right() + 6.0;
            crate::egui_shell::ui_kit::paint_hline_snapped(
                ui.painter(),
                seam_left,
                seam_right,
                seam_y,
                Stroke::new(ctx_in.tokens.metrics.stroke_thin_pt, ctx_in.tokens.divider),
            );
            let total_w = ui.available_width().max(80.0);
            let s = footer_ui_scale(ctx_in.tokens);
            let eff_w = (total_w / s).max(80.0);
            let show_preview_filter = app.preview_filter != CanvasPreviewFilter::Normal || views.status_footer.preview_filter_open;
            let show_perf_telemetry = views.status_footer.show_perf_telemetry || perf_hud_env_enabled();
            if show_perf_telemetry {
                views.status_footer.perf_hud.record_frame(std::time::Instant::now());
            }
            let preview_label_eff_w = measure_preview_label_eff_w(ui, ctx_in.tokens, app.preview_filter);
            let collapse_inputs = FooterCollapseInputs {
                eff_w,
                show_rulers,
                show_zoom,
                show_preview_filter,
                show_perf_telemetry,
                has_quick_stats,
                has_link,
                is_graph_or_layout,
                preview_label_eff_w,
            };
            let collapse = solve_footer_collapse_state(&collapse_inputs);
            let extra_eff_w = (eff_w - required_footer_eff_w(collapse, &collapse_inputs)).max(0.0);
            report.collapse_state = collapse;

            let focused_secondary =
                app.split.enabled && views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
            let fit_zoom_active = crate::egui_shell::canvas_view::focused_canvas_view(app, views).fit_zoom_active;
            let trailing_flags =
                FooterTrailingFlags { collapse, gallery_open, show_zoom, show_rulers, show_perf_telemetry, fit_zoom_active, focused_secondary };
            let right_budget = trailing_controls_budget_pt(ctx_in.tokens, trailing_flags, app.preview_filter, preview_label_eff_w);

            let has_status_chips = !app.import_warnings.warnings.is_empty()
                || (!app.host_draws_status_toast
                    && (app.canvas_dialogs.figure_export_warning.is_some()
                        || (!views.launcher_open && app.document().total_sheet_count() > 0 && app.canvas_dialogs.status_banner.is_some())));
            let has_canvas_center_text = is_graph_or_layout && (ctx_in.hover_readout.is_some() || app.canvas_dialogs.rulers_visible);
            let middle_empty = !has_quick_stats && !has_link && !gallery_open && !is_welcome && !has_status_chips && !has_canvas_center_text;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0 * s;
                let mut anchors = FooterAnchors {
                    sheet: render_footer_navigation_cluster(
                        ui,
                        app,
                        views,
                        ctx_in,
                        FooterNavLayout { collapse, extra_eff_w, middle_empty },
                        meta,
                        intents,
                    ),
                    ..Default::default()
                };

                if let Some(ref link_info) = link_summary {
                    report.link_indicator_shown = true;
                    let chip_accent = non_blue_text_color(link_info.accent, ctx_in.tokens);
                    let link_max_w = if collapse.ultra_narrow {
                        24.0
                    } else if collapse.truncate_sheet_selector {
                        72.0
                    } else {
                        (160.0 + extra_eff_w * 0.45).min(240.0)
                    };
                    let link_lbl = if collapse.ultra_narrow { "" } else { link_info.badge_text.as_str() };
                    let link_resp = draw_footer_chip(
                        ui,
                        ctx_in.tokens,
                        FooterChipSpec {
                            label: link_lbl,
                            icon: Some(if link_info.broken { IconId::LinkBreak } else { IconId::Link }),
                            a11y_label: collapse.ultra_narrow.then_some(link_info.badge_text.as_str()),
                            tooltip: &link_info.tooltip,
                            max_w: link_max_w,
                            min_w: if collapse.ultra_narrow { 24.0 } else { 36.0 },
                            monospace: false,
                            selected: views.status_footer.link_popover_open,
                            enabled: ctx_in.enabled,
                            accent_override: chip_accent,
                            widget_id: "status.link_indicator",
                            role: "button",
                            command_id: None,
                            disabled_reason: None,
                        },
                        meta,
                    );
                    anchors.link = Some(link_resp.rect);
                    if link_resp.clicked() {
                        let next = !views.status_footer.link_popover_open;
                        close_all_footer_popovers(&mut views.status_footer);
                        views.status_footer.link_popover_open = next;
                    }
                }

                if !app.import_warnings.warnings.is_empty() && ui.available_width() > right_budget + 80.0 * s {
                    let count = app.import_warnings.warnings.len();
                    let pill_word = app.tr("import.warnings.status_pill");
                    let pill_label = format!("{count} {pill_word}");
                    let pill_tip = if app.import_warnings.source_label.is_empty() {
                        app.tr("import.warnings.title").to_owned()
                    } else {
                        format!("{}: {}", app.tr("import.warnings.title"), app.import_warnings.source_label)
                    };
                    let warn_resp = draw_footer_chip(
                        ui,
                        ctx_in.tokens,
                        FooterChipSpec {
                            label: &pill_label,
                            icon: Some(IconId::WarningTriangle),
                            a11y_label: None,
                            tooltip: &pill_tip,
                            max_w: if collapse.truncate_sheet_selector { 82.0 } else { 132.0 },
                            min_w: 44.0,
                            monospace: false,
                            selected: app.canvas_dialogs.active_dialog == crate::dialogs_canvas::ActiveDialog::ImportWarnings,
                            enabled: ctx_in.enabled,
                            accent_override: Some(ctx_in.tokens.warning),
                            widget_id: "status.import_warnings",
                            role: "button",
                            command_id: Some("ui.import.warnings.open"),
                            disabled_reason: None,
                        },
                        meta,
                    );
                    if warn_resp.clicked() {
                        if app.canvas_dialogs.active_dialog == crate::dialogs_canvas::ActiveDialog::ImportWarnings {
                            intents.push(UiIntent::CloseAllModals);
                        } else {
                            intents.push_ui("ui.import.warnings.open", serde_json::json!({}));
                        }
                    }
                }

                if !app.host_draws_status_toast
                    && let Some(warning) = app.canvas_dialogs.figure_export_warning.as_deref()
                    && ui.available_width() > right_budget + 80.0 * s
                {
                    // Figure-export warnings (`GAP-06-02`): the web build has no host toast, so the
                    // shared shell shows them here; clicking the chip dismisses it (`R0.36`).
                    let remaining_w = ((ui.available_width() - right_budget - 8.0 * s) / s.max(0.5)).max(44.0);
                    let warn_resp = draw_footer_chip(
                        ui,
                        ctx_in.tokens,
                        FooterChipSpec {
                            label: warning,
                            icon: Some(IconId::WarningTriangle),
                            a11y_label: None,
                            tooltip: warning,
                            max_w: remaining_w.min(if collapse.truncate_sheet_selector { 120.0 } else { 260.0 }),
                            min_w: 44.0,
                            monospace: false,
                            selected: false,
                            enabled: ctx_in.enabled,
                            accent_override: Some(ctx_in.tokens.warning),
                            widget_id: "status.figure_export_warning",
                            role: "button",
                            command_id: None,
                            disabled_reason: None,
                        },
                        meta,
                    );
                    if warn_resp.clicked() {
                        intents.push(UiIntent::DismissFigureExportWarning);
                    }
                    render_status_chip_context_menu(
                        ui,
                        &warn_resp,
                        ctx_in.tokens,
                        meta,
                        StatusChipMenuSpec {
                            widget_id: "status.figure_export_warning.context",
                            enabled: ctx_in.enabled,
                            message: warning,
                            recent_notices: None,
                        },
                        || intents.push(UiIntent::DismissFigureExportWarning),
                    );
                }

                if !app.host_draws_status_toast
                    && !views.launcher_open
                    && app.document().total_sheet_count() > 0
                    && let Some(banner) = app.canvas_dialogs.status_banner.as_deref()
                    && ui.available_width() > right_budget + 80.0 * s
                {
                    // Surface batch/export errors and non-Welcome-hub status notices in the shared
                    // shell footer; clicking the chip dismisses it (`R0.36`, `R10.48`).
                    let banner_tooltip = format_notice_history_tooltip(
                        banner,
                        app.canvas_dialogs.status_banner_remediation.as_deref(),
                        &app.canvas_dialogs.recent_status_notices,
                    );
                    let (banner_icon, banner_accent) = match app.canvas_dialogs.active_notice().map(|n| n.severity) {
                        Some(crate::dialogs_canvas::NoticeSeverity::Info) => (IconId::CheckCircle, None),
                        Some(crate::dialogs_canvas::NoticeSeverity::Warning) => (IconId::WarningTriangle, Some(ctx_in.tokens.warning)),
                        Some(crate::dialogs_canvas::NoticeSeverity::Error) | None => (IconId::XCircle, Some(ctx_in.tokens.error)),
                    };
                    let remaining_w = ((ui.available_width() - right_budget - 8.0 * s) / s.max(0.5)).max(44.0);
                    let banner_resp = draw_footer_chip(
                        ui,
                        ctx_in.tokens,
                        FooterChipSpec {
                            label: banner,
                            icon: Some(banner_icon),
                            a11y_label: None,
                            tooltip: &banner_tooltip,
                            max_w: remaining_w.min(if collapse.truncate_sheet_selector { 120.0 } else { 260.0 }),
                            min_w: 44.0,
                            monospace: false,
                            selected: false,
                            enabled: ctx_in.enabled,
                            accent_override: banner_accent,
                            widget_id: "status.banner_notice",
                            role: "button",
                            command_id: None,
                            disabled_reason: None,
                        },
                        meta,
                    );
                    ui.ctx().accesskit_node_builder(banner_resp.id, |node| {
                        node.set_description(banner_tooltip.clone());
                    });
                    if banner_resp.clicked() {
                        intents.push(UiIntent::DismissStatusBanner);
                    }
                    let copy_payload = banner_tooltip;
                    let recent_copy_payload = format_recent_notices_copy_text(
                        banner,
                        app.canvas_dialogs.status_banner_remediation.as_deref(),
                        &app.canvas_dialogs.recent_status_notices,
                    );
                    render_status_chip_context_menu(
                        ui,
                        &banner_resp,
                        ctx_in.tokens,
                        meta,
                        StatusChipMenuSpec {
                            widget_id: "status.banner_notice.context",
                            enabled: ctx_in.enabled,
                            message: &copy_payload,
                            recent_notices: Some(&recent_copy_payload),
                        },
                        || intents.push(UiIntent::DismissStatusBanner),
                    );
                    if ui.available_width() > right_budget + 32.0 * s {
                        let copy_tip = tr(ctx_in.tokens.locale, "status.copy_message");
                        let copy_resp = draw_footer_chip(
                            ui,
                            ctx_in.tokens,
                            FooterChipSpec {
                                label: "",
                                icon: Some(IconId::Copy),
                                a11y_label: Some(copy_tip),
                                tooltip: copy_tip,
                                max_w: 26.0,
                                min_w: 24.0,
                                monospace: false,
                                selected: false,
                                enabled: ctx_in.enabled,
                                accent_override: banner_accent,
                                widget_id: "status.banner_notice.copy",
                                role: "button",
                                command_id: None,
                                disabled_reason: None,
                            },
                            meta,
                        );
                        if copy_resp.clicked() {
                            ui.ctx().copy_text(copy_payload);
                        }
                    }
                }

                let summary_max_slot = if collapse.truncate_sheet_selector { 260.0 } else { 420.0 } * s;
                let avail_for_summary = ui.available_width() - right_budget;
                let (stats_anchor, active_stats) = if avail_for_summary >= 24.0 * s {
                    let center_budget = avail_for_summary.min(summary_max_slot);
                    render_footer_center_readout(
                        ui,
                        app,
                        views,
                        ctx_in,
                        FooterCenterSpec { budget: center_budget, verbosity: collapse.quick_stats },
                        meta,
                        &mut report,
                    )
                } else {
                    (None, None)
                };
                anchors.stats = stats_anchor;

                let (preview_anchor, zoom_anchor) = render_footer_trailing_controls(ui, app, views, ctx_in, trailing_flags, meta, intents);
                anchors.preview_filter = preview_anchor;
                anchors.zoom_menu = zoom_anchor;

                if !ctx_in.enabled {
                    close_all_footer_popovers(&mut views.status_footer);
                } else {
                    render_footer_popovers(
                        ui,
                        app,
                        views,
                        FooterPopoverData {
                            tokens: ctx_in.tokens,
                            anchors: &anchors,
                            focused_sheet_id: ctx_in.focused_sheet_id,
                            link_summary: link_summary.as_ref(),
                            active_stats: active_stats.as_ref(),
                            gallery_open,
                            fit_zoom_active,
                            focused_secondary,
                        },
                        meta,
                        intents,
                    );
                }
            });
        })
        .response
        .rect;

    report.footer_rect_pt = Some(resp);
    report
}

struct StatusChipMenuSpec<'a> {
    widget_id: &'a str,
    enabled: bool,
    message: &'a str,
    recent_notices: Option<&'a str>,
}

fn render_status_chip_context_menu(
    ui: &egui::Ui,
    chip_resp: &egui::Response,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: StatusChipMenuSpec<'_>,
    on_dismiss: impl FnOnce(),
) {
    use crate::egui_shell::ui_kit::{ActionMenuEntry, ActionMenuItem, ActionMenuSpec, action_menu_popup};
    let StatusChipMenuSpec { widget_id, enabled, message, recent_notices } = spec;
    let state_id = egui::Id::unique(("egui_shell.footer.chip_ctx", widget_id));
    if !enabled {
        ui.ctx().data_mut(|d| d.remove::<egui::Pos2>(state_id));
        return;
    }
    if chip_resp.secondary_clicked() {
        let anchor = chip_resp.interact_pointer_pos().unwrap_or_else(|| chip_resp.rect.center());
        ui.ctx().data_mut(|d| d.insert_temp(state_id, anchor));
    } else if chip_resp.clicked() {
        ui.ctx().data_mut(|d| d.remove::<egui::Pos2>(state_id));
    }
    let Some(pointer) = ui.ctx().data(|d| d.get_temp::<egui::Pos2>(state_id)) else {
        return;
    };
    let copy_lbl = tr(tokens.locale, "status.copy_message");
    let dismiss_lbl = tr(tokens.locale, "results.banner.dismiss");
    let copy_wid = format!("{widget_id}.copy");
    let copy_recent_wid = format!("{widget_id}.copy_recent");
    let dismiss_wid = format!("{widget_id}.dismiss");
    let mut entries = Vec::with_capacity(3);
    entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item(&copy_wid, copy_lbl)));
    let recent_idx = if recent_notices.is_some() {
        let idx = entries.len();
        entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item(&copy_recent_wid, tr(tokens.locale, "status.notices.copy_recent"))));
        Some(idx)
    } else {
        None
    };
    let dismiss_idx = entries.len();
    entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item(&dismiss_wid, dismiss_lbl)));
    let out = action_menu_popup(ui.ctx(), tokens, Some(meta), ActionMenuSpec::context(state_id, widget_id, "Status Actions", pointer), &entries);
    match out.clicked_entry {
        Some(0) => {
            ui.ctx().copy_text(message.to_owned());
            ui.ctx().data_mut(|d| d.remove::<egui::Pos2>(state_id));
        }
        Some(i) if recent_idx == Some(i) => {
            if let Some(recent) = recent_notices {
                ui.ctx().copy_text(recent.to_owned());
            }
            ui.ctx().data_mut(|d| d.remove::<egui::Pos2>(state_id));
        }
        Some(i) if i == dismiss_idx => {
            on_dismiss();
            ui.ctx().data_mut(|d| d.remove::<egui::Pos2>(state_id));
        }
        _ if out.dismissed => {
            ui.ctx().data_mut(|d| d.remove::<egui::Pos2>(state_id));
        }
        _ => {}
    }
}
