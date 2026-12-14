//! Responsive footer collapse cascade, coordinate mapping, and zoom/sheet-selection helpers (`R31.4`).

use curvebook_doc::{ProjectDocument, SheetId, SheetSection};
use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use egui::{Pos2, Rect, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::ICON_BADGE_PT;
use crate::egui_shell::{EguiShellViewState, PendingUiIntents, ResponsiveShellLayout, Tokens, UiIntent};

pub(super) const FOOTER_CTRL_H: f32 = 24.0;

/// Preview-filter display tier in the status footer collapse cascade (`R31.4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PreviewFilterCollapse {
    #[default]
    IconAndLabel,
    IconOnly,
    Hidden,
}

/// Quick-Stats verbosity tier in the status footer collapse cascade (`R31.4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QuickStatsVerbosity {
    #[default]
    Full,
    Medium,
    Minimal,
}

/// Deterministic responsive collapse decisions for the 11-slot status footer (`R31.4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FooterCollapseState {
    pub hide_rulers: bool,
    pub preview_filter: PreviewFilterCollapse,
    pub quick_stats: QuickStatsVerbosity,
    pub collapse_kind_buttons: bool,
    pub hide_gallery: bool,
    pub zoom_menu_only: bool,
    pub truncate_sheet_selector: bool,
    pub ultra_narrow: bool,
}

#[derive(Clone, Copy)]
pub(super) struct FooterTrailingFlags {
    pub(super) collapse: FooterCollapseState,
    pub(super) gallery_open: bool,
    pub(super) show_zoom: bool,
    pub(super) show_rulers: bool,
    pub(super) fit_zoom_active: bool,
    pub(super) focused_secondary: bool,
}

pub(super) struct FooterCollapseInputs {
    pub(super) eff_w: f32,
    pub(super) show_rulers: bool,
    pub(super) show_zoom: bool,
    pub(super) show_preview_filter: bool,
    pub(super) has_quick_stats: bool,
    pub(super) has_link: bool,
    pub(super) is_graph_or_layout: bool,
    pub(super) preview_label_eff_w: f32,
}

#[derive(Clone, Copy)]
pub(super) struct FooterNavLayout {
    pub(super) collapse: FooterCollapseState,
    pub(super) extra_eff_w: f32,
}

#[inline]
pub(super) fn footer_ui_scale(tokens: &Tokens) -> f32 {
    (tokens.metrics.font_ui_small_pt / 11.5).clamp_or_lo(0.75, 3.0)
}

#[inline]
pub(super) fn footer_ctrl_h(tokens: &Tokens) -> f32 {
    (tokens.metrics.status_bar_h - 2.0).max(FOOTER_CTRL_H).min(tokens.metrics.min_hit_target_pt.max(FOOTER_CTRL_H))
}

pub(super) fn preview_filter_short_label(filter: CanvasPreviewFilter) -> &'static str {
    match filter {
        CanvasPreviewFilter::Normal => "Preview",
        CanvasPreviewFilter::Deuteranopia => "Deuteranopia",
        CanvasPreviewFilter::Protanopia => "Protanopia",
        CanvasPreviewFilter::Tritanopia => "Tritanopia",
        CanvasPreviewFilter::GrayscalePrint => "Grayscale",
    }
}

pub(super) fn first_sheet_in_section(doc: &ProjectDocument, section: SheetSection) -> Option<&SheetId> {
    match section {
        SheetSection::Data => doc.data_sheets.first().map(|s| &s.id),
        SheetSection::Info => doc.info_sheets.first().map(|s| &s.id),
        SheetSection::Analyses => doc.result_sheets.first().map(|s| &s.id),
        SheetSection::Graphs => doc.graph_sheets.first().map(|s| &s.id),
        SheetSection::Layouts => doc.layout_sheets.first().map(|s| &s.id),
    }
}

pub(super) fn resolve_kind_target_sheet(doc: &ProjectDocument, views: &EguiShellViewState, section: SheetSection) -> Option<SheetId> {
    if let Some(mru) = views.mru_sheet_for_kind(doc, section) {
        return Some(mru.clone());
    }
    first_sheet_in_section(doc, section).cloned()
}

pub(super) fn doc_has_any_sheet(doc: &ProjectDocument) -> bool {
    !doc.data_sheets.is_empty()
        || !doc.info_sheets.is_empty()
        || !doc.result_sheets.is_empty()
        || !doc.graph_sheets.is_empty()
        || !doc.layout_sheets.is_empty()
}

pub(super) fn emit_select_sheet_from_footer(gallery_open: bool, target_id: &SheetId, intents: &mut PendingUiIntents) {
    if gallery_open {
        intents.push_ui("ui.gallery.toggle", json!({ "open": false }));
    }
    intents.push_engine("sheet.select", json!({ "sheet_id": target_id.as_str() }));
}

pub(super) fn emit_fit_zoom_toggle(
    app: &UiApp,
    views: &mut EguiShellViewState,
    gallery_open: bool,
    fit_zoom_active: bool,
    focused_secondary: bool,
    intents: &mut PendingUiIntents,
) {
    const GALLERY_MIN_ZOOM_PT: f32 = 120.0;
    const GALLERY_MAX_ZOOM_PT: f32 = 260.0;
    if gallery_open {
        views.center_stage.gallery_zoom_pt =
            crate::egui_shell::center_stage::compute_gallery_fit_zoom_pt(views.center_stage.gallery_last_stage_w_pt, app.nav.gallery.cards.len())
                .clamp_or_lo(GALLERY_MIN_ZOOM_PT, GALLERY_MAX_ZOOM_PT);
        return;
    }
    let focused_view = if focused_secondary { &views.center_stage.secondary_canvas_view } else { &views.canvas_view };
    let zoom = focused_view.manual_zoom;
    let pre_fit_slot = if focused_secondary { &mut views.status_footer.secondary_pre_fit_zoom } else { &mut views.status_footer.pre_fit_zoom };
    if fit_zoom_active {
        let restore_zoom = pre_fit_slot.take().unwrap_or(1.0);
        intents.push(UiIntent::SetCanvasZoom { zoom: restore_zoom });
    } else {
        *pre_fit_slot = Some(zoom);
        intents.push_ui("ui.zoom.fitSheet", json!({}));
    }
}

#[must_use]
pub(super) fn center_stage_cursor_coords(
    ui: &egui::Ui,
    app: &UiApp,
    views: &EguiShellViewState,
    layout: ResponsiveShellLayout,
    focused_sheet_id: Option<&SheetId>,
) -> Option<(f64, f64)> {
    let pos = ui.ctx().pointer_latest_pos()?;
    let doc = app.document();
    let focused_view = crate::egui_shell::canvas_view::focused_canvas_view(app, views);
    if let Some(active_id) = focused_sheet_id
        && focused_view.last_active_paper_sheet_id.as_ref() == Some(active_id)
        && (doc.graph_sheet(active_id).is_some() || doc.layout_sheet(active_id).is_some())
        && let (Some(paper), Some([scene_w, scene_h])) = (focused_view.last_paper_rect_pt, focused_view.last_scene_size_pt)
    {
        if !paper.contains(pos) {
            return None;
        }
        let rel_x = f64::from(pos.x - paper.left()) / f64::from(paper.width().max(1.0)) * scene_w;
        let rel_y = f64::from(pos.y - paper.top()) / f64::from(paper.height().max(1.0)) * scene_h;
        return Some((rel_x, rel_y));
    }

    let stage_x = if layout.rtl_mirrored { layout.trailing_dock_w_pt } else { layout.leading_dock_w_pt };
    let stage_rect = Rect::from_min_size(
        Pos2::new(stage_x, layout.top_chrome_h_pt),
        Vec2::new(layout.center_stage_w_pt.max(0.0), layout.center_stage_h_pt.max(0.0)),
    );
    if !stage_rect.contains(pos) {
        return None;
    }
    let zoom = focused_view.manual_zoom.clamp_or_lo(0.1, 8.0);
    let pan = focused_view.pan_pt;
    let rel_x = f64::from(pos.x - stage_rect.min.x - pan[0]) / zoom;
    let rel_y = f64::from(pos.y - stage_rect.min.y - pan[1]) / zoom;
    Some((rel_x, rel_y))
}

pub(super) fn measure_preview_label_eff_w(ui: &egui::Ui, tokens: &Tokens, filter: CanvasPreviewFilter) -> f32 {
    let s = footer_ui_scale(tokens);
    let font_id = egui::FontId::proportional(tokens.metrics.font_ui_small_pt);
    let icon_reserve = ICON_BADGE_PT * s.min(1.5) + tokens.metrics.space_xs;
    let label = preview_filter_short_label(filter);
    let text_w = ui.fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font_id, tokens.text_primary).size().x);
    ((icon_reserve + text_w) / s + 12.0).clamp_or_lo(56.0, 108.0)
}

pub(super) fn required_footer_eff_w(state: FooterCollapseState, inp: &FooterCollapseInputs) -> f32 {
    let mut left = 56.0 + 9.0; // back + forward + divider
    if !state.hide_gallery {
        left += 28.0;
    }
    left += 9.0; // divider before sheet switcher
    left += if state.truncate_sheet_selector { 72.0 } else { 144.0 };
    if inp.has_link {
        left += if state.truncate_sheet_selector { 72.0 } else { 116.0 };
    }

    let center = if inp.has_quick_stats {
        match state.quick_stats {
            QuickStatsVerbosity::Full => 320.0,
            QuickStatsVerbosity::Medium => 170.0,
            QuickStatsVerbosity::Minimal => 72.0,
        }
    } else if inp.is_graph_or_layout {
        136.0
    } else {
        112.0
    };

    let mut right = 0.0_f32;
    if inp.show_zoom {
        right += if state.zoom_menu_only { 140.0 } else { 198.0 };
    }
    let show_preview = inp.show_preview_filter && !matches!(state.preview_filter, PreviewFilterCollapse::Hidden);
    let has_view_toggles = (inp.show_rulers && !state.hide_rulers) || show_preview;
    if inp.show_zoom && has_view_toggles {
        right += 9.0;
    }
    if inp.show_rulers && !state.hide_rulers {
        right += 92.0;
    }
    if show_preview {
        right += match state.preview_filter {
            PreviewFilterCollapse::IconAndLabel => inp.preview_label_eff_w + 4.0,
            PreviewFilterCollapse::IconOnly => 28.0,
            PreviewFilterCollapse::Hidden => 0.0,
        };
    }

    left + center + right
}

/// Deterministic width-collapse cascade (`R31.4`):
/// `Rulers (hide)` -> `Preview filter (icon-only -> hide)` -> `Quick-Stats (n · Mean · SD -> n)`
/// -> `Gallery (hide)` -> `Zoom shrinks to Fit/% menu only` -> `Sheet selector truncates to minimum width`.
pub(super) fn solve_footer_collapse_state(inp: &FooterCollapseInputs) -> FooterCollapseState {
    let mut state = FooterCollapseState {
        collapse_kind_buttons: true,
        preview_filter: if inp.show_preview_filter { PreviewFilterCollapse::IconAndLabel } else { PreviewFilterCollapse::Hidden },
        ..FooterCollapseState::default()
    };
    if required_footer_eff_w(state, inp) <= inp.eff_w {
        return state;
    }
    if inp.show_rulers {
        state.hide_rulers = true;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
    }
    if inp.show_preview_filter {
        state.preview_filter = PreviewFilterCollapse::IconOnly;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
        state.preview_filter = PreviewFilterCollapse::Hidden;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
    }
    if inp.has_quick_stats {
        state.quick_stats = QuickStatsVerbosity::Medium;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
        state.quick_stats = QuickStatsVerbosity::Minimal;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
    }
    state.hide_gallery = true;
    if required_footer_eff_w(state, inp) <= inp.eff_w {
        return state;
    }
    if inp.show_zoom {
        state.zoom_menu_only = true;
        if required_footer_eff_w(state, inp) <= inp.eff_w {
            return state;
        }
    }
    state.truncate_sheet_selector = true;
    state.ultra_narrow = inp.eff_w < 540.0;
    state
}

pub(super) fn trailing_controls_budget_pt(
    tokens: &Tokens,
    flags: FooterTrailingFlags,
    preview_filter: CanvasPreviewFilter,
    preview_eff_w: f32,
) -> f32 {
    let s = footer_ui_scale(tokens);
    let mut w = 0.0_f32;
    if flags.show_zoom {
        let zoom_eff = if flags.collapse.ultra_narrow {
            52.0
        } else if flags.collapse.zoom_menu_only {
            130.0
        } else {
            186.0
        };
        w += zoom_eff * s;
    }
    let has_view_toggles =
        (flags.show_rulers && !flags.collapse.hide_rulers) || !matches!(flags.collapse.preview_filter, PreviewFilterCollapse::Hidden);
    if flags.show_zoom && has_view_toggles {
        w += 9.0 * s;
    }
    if flags.show_rulers && !flags.collapse.hide_rulers {
        w += 92.0 * s;
    }
    w += match flags.collapse.preview_filter {
        PreviewFilterCollapse::IconAndLabel => (preview_eff_w + 4.0) * s,
        PreviewFilterCollapse::IconOnly => 28.0 * s,
        PreviewFilterCollapse::Hidden => 0.0,
    };
    let _ = preview_filter;
    w + 8.0 * s
}
