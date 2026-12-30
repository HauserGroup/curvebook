//! Bottom diagnostic, graph-clipping, and linked-region banners for `CenterStage`.

use std::sync::Arc;

use curvebook_math::SafeClamp;

use crate::egui_shell::status_footer::links::{ProjectReopenRollup, collect_project_reopen_rollup};

use super::{
    AssumptionDiagnosticBanner, CornerRadius, EguiShellViewState, FrameInspectMeta, GraphSheet, Id, Order, PendingUiIntents, Rect,
    ResponsiveShellLayout, RichText, Sense, SheetId, Stroke, StrokeKind, Tokens, UiApp, UiIntent, ZLayer, inspect_input, json, pos2,
    preflight_check_scene, render_horizontal_line_comparison_popup, tr, tr_or_fallback, trigger_horizontal_line_comparison, vec2,
};

#[derive(Debug, Clone)]
pub(super) struct GraphBannerNotice {
    pub(super) code: String,
    pub(super) message: String,
}

#[derive(Debug, Clone)]
pub(super) struct GraphAdvisoryNotice {
    pub(super) code: String,
    pub(super) message: String,
    pub(super) suggestion: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) enum BottomBannerKind {
    ResultDiagnostic { sheet_id: SheetId, banner: AssumptionDiagnosticBanner },
    GraphClipping { sheet_id: SheetId, count: usize, notices: Vec<GraphBannerNotice>, show_fit_range: bool },
    GraphAdvisory { sheet_id: SheetId, advisories: Vec<GraphAdvisoryNotice> },
    DataLinkedRegion { sheet_id: SheetId, region_count: usize, upstream_id: Option<SheetId>, has_external: bool, has_unauthorized_external: bool },
    ExternalFileChanged { sheet_id: SheetId, files: Vec<String> },
    ProjectReopenRollup { sheet_id: SheetId, rollup: Arc<ProjectReopenRollup> },
}

fn interpret_shows_banner_warning(
    app: &UiApp,
    views: &EguiShellViewState,
    layout: ResponsiveShellLayout,
    sheet_id: &SheetId,
    rs: &curvebook_doc::ResultSheet,
    banner: &AssumptionDiagnosticBanner,
) -> bool {
    // Keep the direct bottom banner for nonlinear fits (which have fit-specific actions not in Interpret).
    if matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::NonlinearRegression(_)) {
        return false;
    }
    if !layout.trailing_visible || layout.trailing_collapsed_to_rail {
        return false;
    }
    if app.split.effective_inspector_target(app.document()) != Some(sheet_id) {
        return false;
    }
    if views.trailing_studio.results_tab != crate::egui_shell::trailing_studio::ResultsStudioTab::Assumptions {
        return false;
    }
    if views.trailing_studio.results.severity_flagged_only
        && !matches!(banner.severity, curvebook_doc::ChecklistStatus::Warn | curvebook_doc::ChecklistStatus::Violated)
    {
        return false;
    }
    rs.checklist.iter().any(|c| c.status == banner.severity)
}

pub(crate) fn result_diagnostic_banner_key(banner: &AssumptionDiagnosticBanner) -> String {
    format!("result:{:?}:{}:{}", banner.severity, banner.summary, banner.limitation_note)
}

fn graph_clipping_banner_key(notices: &[GraphBannerNotice]) -> String {
    let mut out = String::from("clip:");
    for (idx, n) in notices.iter().enumerate() {
        if idx > 0 {
            out.push('|');
        }
        out.push_str(&n.code);
        out.push(':');
        out.push_str(&n.message);
    }
    out
}

fn linked_region_banner_key(region_count: usize, has_external: bool, has_unauthorized_external: bool) -> String {
    format!("linked:{region_count}:{has_external}:{has_unauthorized_external}")
}

fn banner_dismiss_key(kind: &BottomBannerKind) -> Option<String> {
    match kind {
        BottomBannerKind::ResultDiagnostic { banner, .. } => Some(result_diagnostic_banner_key(banner)),
        BottomBannerKind::GraphClipping { notices, .. } => Some(graph_clipping_banner_key(notices)),
        BottomBannerKind::DataLinkedRegion { region_count, has_external, has_unauthorized_external, .. } => {
            Some(linked_region_banner_key(*region_count, *has_external, *has_unauthorized_external))
        }
        BottomBannerKind::GraphAdvisory { .. } | BottomBannerKind::ExternalFileChanged { .. } | BottomBannerKind::ProjectReopenRollup { .. } => None,
    }
}

fn is_banner_dismissed(views: &EguiShellViewState, app: &UiApp, sheet_id: &SheetId, key: &str) -> bool {
    views.center_stage.dismissed_banner_keys.iter().any(|(sid, k)| sid == sheet_id && k == key)
        || app.egui_views.center_stage.dismissed_banner_keys.iter().any(|(sid, k)| sid == sheet_id && k == key)
}

pub(super) fn detect_bottom_banner(
    ctx: &egui::Context,
    app: &UiApp,
    views: &EguiShellViewState,
    layout: ResponsiveShellLayout,
    active_sheet_id: Option<&SheetId>,
) -> Option<BottomBannerKind> {
    let sheet_id = active_sheet_id?;
    let doc = app.document();

    if let Some(rs) = doc.result_sheet(sheet_id)
        && let Some(banner) = AssumptionDiagnosticBanner::from_result_localized(rs, app.locale.as_str())
        && !interpret_shows_banner_warning(app, views, layout, sheet_id, rs, &banner)
        && !is_banner_dismissed(views, app, sheet_id, &result_diagnostic_banner_key(&banner))
    {
        return Some(BottomBannerKind::ResultDiagnostic { sheet_id: sheet_id.clone(), banner });
    }

    if let Some(gs) = doc.graph_sheet(sheet_id) {
        let (count, notices, advisories, show_fit_range) = collect_graph_clipping_warnings(ctx, app, gs);
        if count > 0 && !is_banner_dismissed(views, app, sheet_id, &graph_clipping_banner_key(&notices)) {
            return Some(BottomBannerKind::GraphClipping { sheet_id: sheet_id.clone(), count, notices, show_fit_range });
        }
        if !advisories.is_empty() {
            return Some(BottomBannerKind::GraphAdvisory { sheet_id: sheet_id.clone(), advisories });
        }
    }

    if let Some(ls) = doc.layout_sheet(sheet_id) {
        let (count, notices) = collect_layout_clipping_warnings(ctx, app, ls);
        if count > 0 && !is_banner_dismissed(views, app, sheet_id, &graph_clipping_banner_key(&notices)) {
            return Some(BottomBannerKind::GraphClipping { sheet_id: sheet_id.clone(), count, notices, show_fit_range: false });
        }
    }

    if !app.external_link_watch.0.changed.is_empty() {
        let files = app.external_link_watch.0.changed_file_names();
        return Some(BottomBannerKind::ExternalFileChanged { sheet_id: sheet_id.clone(), files });
    }

    let reopen_armed = views.center_stage.reopen_rollup_armed || app.egui_views.center_stage.reopen_rollup_armed;
    let reopen_dismissed = views.center_stage.reopen_rollup_dismissed || app.egui_views.center_stage.reopen_rollup_dismissed;
    if reopen_armed && !reopen_dismissed {
        let rollup = cached_project_reopen_rollup(ctx, app);
        if !rollup.is_empty() {
            return Some(BottomBannerKind::ProjectReopenRollup { sheet_id: sheet_id.clone(), rollup });
        }
    }

    if let Some(ds) = doc.data_sheet(sheet_id)
        && !ds.linked_regions.is_empty()
    {
        let active_regions: Vec<_> = ds
            .linked_regions
            .iter()
            .filter(|r| match r.spec.source.upstream_sheet_id() {
                Some(id) => doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some(),
                None => !matches!(r.spec.source, curvebook_doc::LinkSource::Clipboard),
            })
            .collect();
        if !active_regions.is_empty() {
            let upstream = active_regions.iter().filter_map(|r| r.spec.source.upstream_sheet_id()).next().cloned();
            let has_external = active_regions.iter().any(|r| r.spec.source.is_external());
            let has_unauthorized_external = active_regions.iter().any(|r| {
                r.spec.source.is_external() && !crate::egui_shell::app_modals::external_links::is_external_link_authorized(app, &r.spec.source)
            });
            let key = linked_region_banner_key(active_regions.len(), has_external, has_unauthorized_external);
            if !is_banner_dismissed(views, app, sheet_id, &key) {
                return Some(BottomBannerKind::DataLinkedRegion {
                    sheet_id: sheet_id.clone(),
                    region_count: active_regions.len(),
                    upstream_id: upstream,
                    has_external,
                    has_unauthorized_external,
                });
            }
        }
    }

    None
}

#[derive(Clone)]
struct CachedGraphClipWarnings {
    mutation_seq: u64,
    notices: Vec<GraphBannerNotice>,
    advisories: Vec<GraphAdvisoryNotice>,
    show_fit_range: bool,
}

#[derive(Clone)]
struct CachedProjectReopenRollup {
    mutation_seq: u64,
    rollup: Arc<ProjectReopenRollup>,
}

fn cached_project_reopen_rollup(ctx: &egui::Context, app: &UiApp) -> Arc<ProjectReopenRollup> {
    let seq = app.mutation_seq();
    let cache_id = egui::Id::unique("egui_shell.project_reopen_rollup");
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedProjectReopenRollup>(cache_id))
        && cached.mutation_seq == seq
    {
        return cached.rollup;
    }
    let rollup = Arc::new(collect_project_reopen_rollup(app));
    ctx.data_mut(|d| {
        d.insert_temp(cache_id, CachedProjectReopenRollup { mutation_seq: seq, rollup: Arc::clone(&rollup) });
    });
    rollup
}

fn has_manual_axis_bounds(gs: &GraphSheet) -> bool {
    let any_manual = |axis: &curvebook_doc::AxisSpec| axis.segments.iter().any(|s| s.min.is_some() || s.max.is_some());
    any_manual(&gs.spec.x_axis) || any_manual(&gs.spec.y_axis) || gs.spec.y2_axis.as_ref().is_some_and(any_manual)
}

fn is_axis_range_or_data_clipping_code(code: &str) -> bool {
    matches!(
        code,
        "invalid_axis_domain"
            | "invalid_axis_bounds"
            | "axis_segment_out_of_range"
            | "axis_break_gap_skipped"
            | "axis_domain_clip"
            | "display_omission_axis_break"
            | "display_omission_frame_clipped"
            | "display_omission_non_positive_log"
            | "display_omission_out_of_domain"
            | "log_axis_floor_clip"
            | "non_positive_on_log_axis"
            | "violin_tails_clamped"
            | "data_clipped"
            | "points_outside_axis_range"
    )
}

fn humanize_graph_notice(message: &str) -> String {
    let trimmed = message.trim();
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(trimmed.len());
    if first.is_ascii_lowercase() {
        out.push(first.to_ascii_uppercase());
    } else {
        out.push(first);
    }
    out.push_str(chars.as_str());
    out
}

fn push_unique_notice(notices: &mut Vec<GraphBannerNotice>, code: &str, raw_message: &str) {
    let message = humanize_graph_notice(raw_message);
    if message.is_empty() {
        return;
    }
    if notices.iter().any(|existing| existing.code == code && existing.message == message) {
        return;
    }
    notices.push(GraphBannerNotice { code: code.to_owned(), message });
}

fn collect_graph_clipping_warnings(
    ctx: &egui::Context,
    app: &UiApp,
    gs: &GraphSheet,
) -> (usize, Vec<GraphBannerNotice>, Vec<GraphAdvisoryNotice>, bool) {
    let seq = app.mutation_seq();
    let cache_id = egui::Id::unique(("egui_shell.graph_clip_warnings", gs.id.as_str()));
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedGraphClipWarnings>(cache_id))
        && cached.mutation_seq == seq
    {
        return (cached.notices.len(), cached.notices, cached.advisories, cached.show_fit_range);
    }

    let mut notices = Vec::new();
    let mut advisories = Vec::new();
    if let Some(scene) = crate::egui_shell::canvas_view::resolve_cached_scene(ctx, app, &gs.id, "canvas") {
        for w in &scene.warnings {
            match w.severity {
                curvebook_chart::ChartWarningSeverity::Error | curvebook_chart::ChartWarningSeverity::Notice => {
                    push_unique_notice(&mut notices, &w.code, &w.message);
                }
                curvebook_chart::ChartWarningSeverity::Advisory => {
                    let message = humanize_graph_notice(&w.message);
                    if !message.is_empty() && !advisories.iter().any(|a: &GraphAdvisoryNotice| a.code == w.code) {
                        advisories.push(GraphAdvisoryNotice { code: w.code.clone(), message, suggestion: w.suggestion.clone() });
                    }
                }
            }
        }
        for pf in preflight_check_scene(&scene) {
            if !pf.severity.eq_ignore_ascii_case("info") {
                push_unique_notice(&mut notices, &pf.code, &pf.message);
            }
        }
    }
    if notices.is_empty() && gs.spec.x_axis.segments.iter().any(|s| s.min.is_some() && s.max.is_some() && s.min >= s.max) {
        push_unique_notice(&mut notices, "invalid_axis_bounds", "Invalid axis segment bounds clip plotted data.");
    }
    let show_fit_range = has_manual_axis_bounds(gs) || notices.iter().any(|n| is_axis_range_or_data_clipping_code(&n.code));
    ctx.data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedGraphClipWarnings { mutation_seq: seq, notices: notices.clone(), advisories: advisories.clone(), show_fit_range },
        );
    });
    (notices.len(), notices, advisories, show_fit_range)
}

fn collect_layout_clipping_warnings(ctx: &egui::Context, app: &UiApp, ls: &curvebook_doc::LayoutSheet) -> (usize, Vec<GraphBannerNotice>) {
    let seq = app.mutation_seq();
    let cache_id = egui::Id::unique(("egui_shell.layout_clip_warnings", ls.id.as_str()));
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedGraphClipWarnings>(cache_id))
        && cached.mutation_seq == seq
    {
        return (cached.notices.len(), cached.notices);
    }

    let mut notices = Vec::new();
    if let Some(scene) = crate::egui_shell::canvas_view::resolve_cached_scene(ctx, app, &ls.id, "canvas") {
        for w in &scene.warnings {
            if !matches!(w.severity, curvebook_chart::ChartWarningSeverity::Advisory) {
                push_unique_notice(&mut notices, &w.code, &w.message);
            }
        }
        for pf in preflight_check_scene(&scene) {
            if !pf.severity.eq_ignore_ascii_case("info") {
                push_unique_notice(&mut notices, &pf.code, &pf.message);
            }
        }
    }
    ctx.data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedGraphClipWarnings { mutation_seq: seq, notices: notices.clone(), advisories: Vec::new(), show_fit_range: false },
        );
    });
    (notices.len(), notices)
}

const SINGLE_ROW_MIN_TEXT_W: f32 = 220.0;

struct BannerBtnSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    min_w: f32,
    selected: bool,
    rank: Option<crate::menus::ActionRank>,
}

fn measure_banner_text_btn_w(ctx: &egui::Context, tokens: &Tokens, label: &str, min_w: f32) -> f32 {
    let m = tokens.metrics;
    let font = egui::FontId::proportional(m.font_ui_small_pt);
    let gw = ctx.fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font, tokens.text_primary).size().x);
    (gw + m.space_lg + 2.0).max(min_w).max(m.min_hit_target_pt)
}

fn render_banner_action_btn(btns: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: BannerBtnSpec<'_>, enabled: bool) -> bool {
    let m = tokens.metrics;
    let (_, clicked) = crate::egui_shell::ui_kit::secondary_button(
        btns,
        tokens,
        Some(meta),
        crate::egui_shell::ui_kit::ButtonSpec {
            widget_id: spec.widget_id,
            command_id: spec.command_id,
            font_size: m.font_ui_small_pt,
            selected: spec.selected,
            enabled,
            accent_text_when_selected: true,
            a11y_selectable: spec.selected,
            border: crate::egui_shell::ui_kit::ButtonBorder::QuietHairline,
            radius: Some(m.radius_md),
            value: spec.selected.then(|| json!({ "selected": true })),
            width: crate::egui_shell::ui_kit::ButtonWidth::FitText {
                min_w: spec.min_w.max(m.min_hit_target_pt),
                max_w: btns.available_width().max(m.min_hit_target_pt),
                pad_x: m.space_lg,
            },
            height: m.min_hit_target_pt,
            disabled_reason: (!enabled).then_some("Blocked by modal"),
            z_layer: ZLayer::FloatingOverlay,
            action_rank: spec.rank,
            ..crate::egui_shell::ui_kit::ButtonSpec::new(spec.label)
        },
    );
    clicked && enabled
}

struct BannerIconBtnSpec<'a> {
    widget_id: &'a str,
    icon: crate::egui_shell::icons::IconId,
    label: &'a str,
    selected: bool,
    enabled: bool,
}

fn render_banner_icon_btn(btns: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: BannerIconBtnSpec<'_>) -> bool {
    let BannerIconBtnSpec { widget_id, icon, label, selected, enabled } = spec;
    let m = tokens.metrics;
    let sz = m.min_hit_target_pt;
    let (rect, mut resp) = btns.allocate_exact_size(vec2(sz, sz), if enabled { Sense::click() } else { Sense::hover() });
    if !enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::Default);
    }
    let (bg, mut stroke) = crate::egui_shell::ui_kit::role_colors(
        tokens,
        crate::egui_shell::ui_kit::ButtonRole::Secondary,
        selected,
        enabled,
        enabled && resp.hovered(),
        enabled && resp.is_pointer_button_down_on(),
        crate::egui_shell::ui_kit::ButtonBorder::QuietHairline,
    );
    if enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    crate::egui_shell::ui_kit::paint_rect_snapped(btns.painter(), rect, CornerRadius::same(m.radius_md), bg, stroke, StrokeKind::Inside);
    let icon_side = crate::egui_shell::icons::ICON_INLINE_PT.min((sz - m.space_xs).max(crate::egui_shell::icons::ICON_BADGE_PT));
    let weight = if selected { crate::egui_shell::icons::IconWeight::Fill } else { crate::egui_shell::icons::IconWeight::Regular };
    let fg = if !enabled {
        tokens.text_disabled
    } else if selected {
        tokens.selected_accent_text()
    } else {
        tokens.text_primary
    };
    crate::egui_shell::icons::paint_icon_at(btns.painter(), rect.center(), icon_side, icon, weight, fg);
    let ak_name = label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, ak_name.clone()));
    resp = crate::egui_shell::ui_kit::show_tooltip(
        &resp,
        tokens,
        crate::egui_shell::ui_kit::TooltipSpec {
            title: label,
            shortcut: None,
            summary: None,
            disabled_reason: (!enabled).then_some("Blocked by modal"),
        },
    );
    meta.record_response(
        btns,
        &resp,
        inspect_input(widget_id, "button", label, None, selected.then(|| json!({ "selected": true })), enabled, ZLayer::FloatingOverlay),
    );
    resp.clicked() && enabled
}

/// Keep result-note prose quiet and non-lecturing per `SP10.2`/`SP10.3`/`SP3.3`:
/// no exclamation marks, no lecturing ("you should", "be careful"), and no replacement-test prescriptions.
pub(crate) fn quiet_result_note_text(raw: &str, fallback_subject: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let lecturing_or_prescriptive =
        ["you should", "be careful", "use nonparametric", "use non-parametric", "use spearman", "use student"].iter().any(|kw| lower.contains(kw));
    if lecturing_or_prescriptive {
        return format!("{fallback_subject}: inspect the Diagnostics tab on this result sheet to review assumption details.");
    }
    trimmed.replace('!', ".")
}

pub(super) struct BottomBannerSpec<'a> {
    pub(super) kind: &'a BottomBannerKind,
    pub(super) rect: Rect,
    pub(super) tokens: &'a Tokens,
    pub(super) enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BannerActionTag {
    NlConstraints,
    NlCompareHorizontal,
    ResultInspect,
    GraphFitRange,
    LinkedGotoSource,
    LinkedAuthorize,
    LinkedRefresh,
    LinkedRelink,
    LinkedUnlink,
    ExternalRefresh,
    ReopenJump,
    ReopenRecalculate,
    ReopenAuthorize,
}

struct BannerActionItem<'a> {
    tag: BannerActionTag,
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    min_w: f32,
    rank: Option<crate::menus::ActionRank>,
}

fn collect_banner_action_items<'a>(app: &UiApp, kind: &BottomBannerKind, locale: &'a str, is_nl_result: bool) -> Vec<BannerActionItem<'a>> {
    let mut items = Vec::new();
    match kind {
        BottomBannerKind::ResultDiagnostic { .. } => {
            if is_nl_result {
                items.push(BannerActionItem {
                    tag: BannerActionTag::NlConstraints,
                    widget_id: "result.diagnostic_banner.constraints",
                    label: tr_or_fallback(locale, "results.banner.constraints", "Constraints"),
                    command_id: Some("ui.editParams.open"),
                    min_w: 68.0,
                    rank: Some(crate::menus::ActionRank::Secondary),
                });
                items.push(BannerActionItem {
                    tag: BannerActionTag::NlCompareHorizontal,
                    widget_id: "result.diagnostic_banner.compare_horizontal",
                    label: tr_or_fallback(locale, "results.banner.compare_horizontal", "Compare vs. Horizontal Line"),
                    command_id: None,
                    min_w: 136.0,
                    rank: None,
                });
            } else {
                items.push(BannerActionItem {
                    tag: BannerActionTag::ResultInspect,
                    widget_id: "result.diagnostic_banner.inspect",
                    label: tr_or_fallback(locale, "w5.banner.inspect", "Inspect Details"),
                    command_id: Some("ui.result.inspectDiagnostics"),
                    min_w: 80.0,
                    rank: None,
                });
            }
        }
        BottomBannerKind::GraphClipping { show_fit_range, .. } => {
            if *show_fit_range {
                items.push(BannerActionItem {
                    tag: BannerActionTag::GraphFitRange,
                    widget_id: "canvas.clipping_banner.fit_range",
                    label: tr(locale, "banner.fit_range"),
                    command_id: Some("graph.setAxes"),
                    min_w: 62.0,
                    rank: None,
                });
            }
        }
        BottomBannerKind::GraphAdvisory { .. } => {}
        BottomBannerKind::DataLinkedRegion { upstream_id, has_external, has_unauthorized_external, .. } => {
            if upstream_id.is_some() {
                items.push(BannerActionItem {
                    tag: BannerActionTag::LinkedGotoSource,
                    widget_id: "canvas.linked_banner.goto_source",
                    label: tr(locale, "banner.go_to_source"),
                    command_id: Some("sheet.select"),
                    min_w: 76.0,
                    rank: None,
                });
            }
            if *has_external {
                if *has_unauthorized_external {
                    items.push(BannerActionItem {
                        tag: BannerActionTag::LinkedAuthorize,
                        widget_id: "canvas.linked_banner.authorize",
                        label: tr(locale, "dialog.external_links.btn_authorize_refresh"),
                        command_id: Some("ui.links.authorizeExternal"),
                        min_w: 112.0,
                        rank: Some(crate::menus::ActionRank::Primary),
                    });
                } else {
                    items.push(BannerActionItem {
                        tag: BannerActionTag::LinkedRefresh,
                        widget_id: "canvas.linked_banner.refresh",
                        label: tr(locale, "banner.linked.refresh"),
                        command_id: Some("ui.links.refreshExternal"),
                        min_w: 68.0,
                        rank: Some(crate::menus::ActionRank::Primary),
                    });
                }
                items.push(BannerActionItem {
                    tag: BannerActionTag::LinkedRelink,
                    widget_id: "canvas.linked_banner.relink",
                    label: tr(locale, "banner.linked.relink"),
                    command_id: Some("ui.links.relinkExternal"),
                    min_w: 68.0,
                    rank: None,
                });
            }
            items.push(BannerActionItem {
                tag: BannerActionTag::LinkedUnlink,
                widget_id: "canvas.linked_banner.unlink",
                label: tr(locale, "banner.unlink_to_edit"),
                command_id: Some("table.clearCells"),
                min_w: 80.0,
                rank: None,
            });
        }
        BottomBannerKind::ExternalFileChanged { .. } => {
            items.push(BannerActionItem {
                tag: BannerActionTag::ExternalRefresh,
                widget_id: "canvas.external_changed_banner.refresh",
                label: tr(locale, "banner.external_changed.refresh_now"),
                command_id: Some("ui.links.refreshExternal"),
                min_w: 92.0,
                rank: Some(crate::menus::ActionRank::Primary),
            });
        }
        BottomBannerKind::ProjectReopenRollup { rollup, .. } => {
            if rollup.primary_jump_target().is_some() {
                let jump_lbl = if !rollup.stale_results.is_empty() {
                    tr(locale, "banner.reopen.jump_to_stale")
                } else {
                    tr(locale, "banner.reopen.jump_to_link")
                };
                items.push(BannerActionItem {
                    tag: BannerActionTag::ReopenJump,
                    widget_id: "project.reopen_banner.jump",
                    label: jump_lbl,
                    command_id: Some("sheet.select"),
                    min_w: 88.0,
                    rank: None,
                });
            }
            if !rollup.stale_results.is_empty() {
                items.push(BannerActionItem {
                    tag: BannerActionTag::ReopenRecalculate,
                    widget_id: "project.reopen_banner.recalculate",
                    label: tr(locale, "banner.reopen.recalculate_all"),
                    command_id: Some("project.recalculate"),
                    min_w: 112.0,
                    rank: Some(crate::menus::ActionRank::Primary),
                });
            }
            if !crate::egui_shell::app_modals::external_links::collect_unauthorized_external_links(app).is_empty() {
                items.push(BannerActionItem {
                    tag: BannerActionTag::ReopenAuthorize,
                    widget_id: "project.reopen_banner.authorize_external",
                    label: tr(locale, "dialog.external_links.btn_authorize_refresh"),
                    command_id: Some("ui.links.authorizeExternal"),
                    min_w: 112.0,
                    rank: Some(crate::menus::ActionRank::Primary),
                });
            }
        }
    }
    items
}

fn dispatch_banner_action(
    tag: BannerActionTag,
    app: &UiApp,
    views: &mut EguiShellViewState,
    kind: &BottomBannerKind,
    has_interpret_entry: bool,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    match (tag, kind) {
        (BannerActionTag::NlConstraints, BottomBannerKind::ResultDiagnostic { sheet_id, .. }) => {
            intents.push_ui("ui.editParams.open", json!({ "sheet_id": sheet_id.as_str(), "tab": "constraints" }));
        }
        (BannerActionTag::NlCompareHorizontal, BottomBannerKind::ResultDiagnostic { sheet_id, .. }) => {
            if views.center_stage.banner_details_open.as_ref() == Some(sheet_id) {
                views.center_stage.banner_details_open = None;
            }
            trigger_horizontal_line_comparison(app.document(), app.mutation_seq(), sheet_id, &mut views.results_view, locale);
        }
        (BannerActionTag::ResultInspect, BottomBannerKind::ResultDiagnostic { sheet_id, banner }) => {
            if has_interpret_entry {
                views.trailing_studio.results_tab = crate::egui_shell::trailing_studio::ResultsStudioTab::Assumptions;
                if !matches!(banner.severity, curvebook_doc::ChecklistStatus::Warn | curvebook_doc::ChecklistStatus::Violated) {
                    views.trailing_studio.results.severity_flagged_only = false;
                }
                if app.split.effective_inspector_target(app.document()) != Some(sheet_id) {
                    intents.push(UiIntent::SwitchInspectorTarget { sheet_id: sheet_id.clone() });
                }
                if !app.nav.inspector_open || views.trailing_collapsed_rail {
                    intents.push(UiIntent::ToggleTrailingCollapsedRail);
                }
            }
            let mut params = json!({ "result_sheet_id": sheet_id.as_str() });
            if let Some(tab_id) = banner.detail_tab_ids.first() {
                params["tab_id"] = json!(tab_id);
            }
            intents.push_ui("ui.result.inspectDiagnostics", params);
        }
        (BannerActionTag::GraphFitRange, BottomBannerKind::GraphClipping { sheet_id, .. }) => {
            intents.push_engine("graph.setAxes", fit_range_axes_params(app.document(), sheet_id));
        }
        (BannerActionTag::LinkedGotoSource, BottomBannerKind::DataLinkedRegion { upstream_id: Some(up_id), .. }) => {
            intents.push_engine("sheet.select", json!({ "sheet_id": up_id.as_str() }));
        }
        (BannerActionTag::LinkedAuthorize | BannerActionTag::ReopenAuthorize, _) => {
            intents.push_ui("ui.links.authorizeExternal", json!({}));
        }
        (BannerActionTag::LinkedRefresh | BannerActionTag::ExternalRefresh, _) => {
            intents.push_ui("ui.links.refreshExternal", json!({}));
        }
        (BannerActionTag::LinkedRelink, BottomBannerKind::DataLinkedRegion { sheet_id, .. }) => {
            intents.push_ui("ui.links.relinkExternal", json!({ "sheet_id": sheet_id.as_str() }));
        }
        (BannerActionTag::LinkedUnlink, BottomBannerKind::DataLinkedRegion { sheet_id, .. }) => {
            intents.push_engine("table.clearCells", json!({ "sheet_id": sheet_id.as_str(), "cells": [], "unlink": true }));
        }
        (BannerActionTag::ReopenJump, BottomBannerKind::ProjectReopenRollup { rollup, .. }) => {
            if let Some(target_id) = rollup.primary_jump_target() {
                intents.push_engine("sheet.select", json!({ "sheet_id": target_id.as_str() }));
            }
        }
        (BannerActionTag::ReopenRecalculate, _) => {
            intents.push_engine("project.recalculate", json!({}));
        }
        _ => {}
    }
}

struct BottomBannerLayoutPlan {
    is_nl_result: bool,
    has_interpret_entry: bool,
    has_why_button: bool,
    stacked: bool,
    text_wrap_w: f32,
    text_h: f32,
    total_h: f32,
}

fn banner_has_why_text(kind: &BottomBannerKind) -> bool {
    match kind {
        BottomBannerKind::ResultDiagnostic { banner, .. } => !banner.limitation_note.is_empty() || banner.diagnostic_metric.is_some(),
        BottomBannerKind::GraphClipping { notices, .. } => !notices.is_empty(),
        BottomBannerKind::GraphAdvisory { advisories, .. } => !advisories.is_empty(),
        BottomBannerKind::DataLinkedRegion { .. } | BottomBannerKind::ExternalFileChanged { .. } | BottomBannerKind::ProjectReopenRollup { .. } => {
            true
        }
    }
}

fn plan_bottom_banner_layout(ctx: &egui::Context, app: &UiApp, kind: &BottomBannerKind, stage_w_pt: f32, tokens: &Tokens) -> BottomBannerLayoutPlan {
    let m = tokens.metrics;
    let pad_l = 10.0_f32;
    let pad_r = m.space_md;
    let pad_y = m.space_xs;
    let gap = m.space_xs;
    let lead_w = 16.0_f32 + gap;
    let inner_w = (stage_w_pt - pad_l - pad_r).max(120.0);

    let is_nl_result = match kind {
        BottomBannerKind::ResultDiagnostic { sheet_id, .. } => {
            app.document().result_sheet(sheet_id).is_some_and(|rs| matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::NonlinearRegression(_)))
        }
        _ => false,
    };
    let has_interpret_entry = match kind {
        BottomBannerKind::ResultDiagnostic { sheet_id, banner } => {
            !is_nl_result && app.document().result_sheet(sheet_id).is_some_and(|rs| rs.checklist.iter().any(|c| c.status == banner.severity))
        }
        _ => false,
    };
    let has_why_button = banner_has_why_text(kind) && !has_interpret_entry;

    let action_items = collect_banner_action_items(app, kind, app.locale.as_str(), is_nl_result);
    let mut btn_widths: Vec<f32> = action_items.iter().map(|a| measure_banner_text_btn_w(ctx, tokens, a.label, a.min_w)).collect();
    if has_why_button {
        btn_widths.push(m.min_hit_target_pt);
    }
    btn_widths.push(m.min_hit_target_pt);

    let actions_w: f32 = btn_widths.iter().sum::<f32>() + gap * (btn_widths.len().saturating_sub(1) as f32);
    let single_row_rem = inner_w - lead_w - actions_w - m.space_md;
    let stacked = single_row_rem < SINGLE_ROW_MIN_TEXT_W;
    let max_prose = crate::egui_shell::ui_kit::PROSE_MAX_WIDTH_PT;
    let text_wrap_w = if stacked { (inner_w - lead_w).clamp_or_lo(80.0, max_prose) } else { single_row_rem.clamp_or_lo(80.0, max_prose) };

    let summary = bottom_banner_summary_text(app, kind);
    let mut fmt = egui::TextFormat::simple(egui::FontId::proportional(m.font_ui_body_pt), tokens.text_primary);
    fmt.line_height = Some(m.line_height_ui_body_pt);
    let mut job = egui::text::LayoutJob::single_section(summary, fmt);
    job.wrap = egui::text::TextWrapping { max_width: text_wrap_w, ..Default::default() };
    let text_h = ctx.fonts_mut(|f| f.layout_job(job).size().y).max(m.line_height_ui_body_pt);

    let btn_h = m.min_hit_target_pt;
    let min_h = super::BOTTOM_BANNER_HEIGHT_PT.clamp_or_lo(btn_h + pad_y * 2.0, 36.0);
    let raw_h = if stacked {
        let mut rows = 1usize;
        let mut cursor = 0.0_f32;
        for &bw in &btn_widths {
            if cursor > 0.0 && cursor + gap + bw > inner_w + 0.5 {
                rows += 1;
                cursor = bw;
            } else if cursor > 0.0 {
                cursor += gap + bw;
            } else {
                cursor = bw;
            }
        }
        let actions_h = (rows as f32) * btn_h + (rows.saturating_sub(1) as f32) * gap;
        (pad_y + text_h.max(18.0) + gap + actions_h + pad_y).ceil()
    } else {
        (pad_y + text_h.max(btn_h) + pad_y).ceil()
    };
    let total_h = raw_h.clamp_or_lo(min_h, 160.0);
    BottomBannerLayoutPlan { is_nl_result, has_interpret_entry, has_why_button, stacked, text_wrap_w, text_h, total_h }
}

fn bottom_banner_summary_text(app: &UiApp, kind: &BottomBannerKind) -> String {
    let locale = app.locale.as_str();
    match kind {
        BottomBannerKind::ResultDiagnostic { banner, .. } => quiet_result_note_text(&banner.summary, "Assumption check"),
        BottomBannerKind::GraphClipping { count, notices, .. } => {
            let unconverged_count = notices.iter().filter(|n| n.code == "unconverged_fitted_curve").count();
            if unconverged_count > 0 && unconverged_count == notices.len() {
                if unconverged_count == 1 {
                    tr(locale, "banner.fit_unconverged_one").to_owned()
                } else {
                    format!("{}: {unconverged_count}", tr(locale, "banner.fit_unconverged_many"))
                }
            } else if unconverged_count > 0 {
                format!("{count} {}", tr(locale, "banner.chart_fit_notices"))
            } else {
                format!("{count} {}", tr(locale, "banner.chart_clipping_notices"))
            }
        }
        BottomBannerKind::GraphAdvisory { advisories, .. } => match advisories.as_slice() {
            [single] => format!("{}: {}", tr(locale, "banner.chart_advisory_one"), single.message),
            many => format!("{} {}", many.len(), tr(locale, "banner.chart_advisory_notices")),
        },
        BottomBannerKind::DataLinkedRegion { region_count, .. } => {
            format!("{region_count} {}", tr(locale, "banner.live_linked_readonly"))
        }
        BottomBannerKind::ExternalFileChanged { files, .. } => {
            let joined = match files.as_slice() {
                [] => String::new(),
                [one] => one.clone(),
                [first, rest @ ..] => format!("{first} (+{})", rest.len()),
            };
            tr(locale, "banner.external_changed").replace("{file}", &joined)
        }
        BottomBannerKind::ProjectReopenRollup { rollup, .. } => rollup.format_summary(locale),
    }
}

pub(super) fn measure_bottom_banner_height_pt(ctx: &egui::Context, app: &UiApp, kind: &BottomBannerKind, stage_w_pt: f32, tokens: &Tokens) -> f32 {
    plan_bottom_banner_layout(ctx, app, kind, stage_w_pt, tokens).total_h
}

pub(super) fn render_bottom_banner(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    spec: BottomBannerSpec<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let BottomBannerSpec { kind, rect, tokens, enabled } = spec;
    let locale = app.locale.as_str();
    let warn_bg = tokens.warning_bg;
    let (bg, border, text_color, is_warning_tone) = match kind {
        BottomBannerKind::ResultDiagnostic { banner, .. } => {
            let warn = matches!(banner.severity, curvebook_doc::ChecklistStatus::Violated | curvebook_doc::ChecklistStatus::Warn);
            if warn { (warn_bg, tokens.warning, tokens.text_primary, true) } else { (tokens.active_bg, tokens.accent, tokens.text_primary, false) }
        }
        BottomBannerKind::GraphClipping { .. } => (warn_bg, tokens.warning, tokens.text_primary, true),
        BottomBannerKind::GraphAdvisory { .. } => (tokens.active_bg, tokens.accent, tokens.text_primary, false),
        BottomBannerKind::DataLinkedRegion { has_unauthorized_external: true, .. } => (warn_bg, tokens.warning, tokens.text_primary, true),
        BottomBannerKind::DataLinkedRegion { .. } => (tokens.active_bg, tokens.accent, tokens.text_primary, false),
        BottomBannerKind::ExternalFileChanged { .. } => (warn_bg, tokens.warning, tokens.text_primary, true),
        BottomBannerKind::ProjectReopenRollup { rollup, .. } => {
            if !rollup.stale_results.is_empty() {
                (warn_bg, tokens.warning, tokens.text_primary, true)
            } else {
                (tokens.active_bg, tokens.accent, tokens.text_primary, false)
            }
        }
    };

    let stroke_color = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { border } else { tokens.divider };
    crate::egui_shell::ui_kit::paint_rect_snapped(
        ui.painter(),
        rect,
        CornerRadius::ZERO,
        bg,
        Stroke::new(tokens.metrics.stroke_thin_pt, stroke_color),
        StrokeKind::Inside,
    );
    let stripe = Rect::from_min_max(rect.min, pos2((rect.left() + 3.0).min(rect.right()), rect.bottom()));
    ui.painter().rect_filled(stripe, CornerRadius::ZERO, border);

    let summary = bottom_banner_summary_text(app, kind);
    let (sheet_id, wid_prefix, why_text): (&SheetId, &str, Option<String>) = match kind {
        BottomBannerKind::ResultDiagnostic { sheet_id, banner } => {
            let why = if banner.limitation_note.is_empty() {
                banner.diagnostic_metric.clone()
            } else {
                Some(quiet_result_note_text(&banner.limitation_note, &summary))
            };
            (sheet_id, "result.diagnostic_banner", why)
        }
        BottomBannerKind::GraphClipping { sheet_id, notices, .. } => {
            let why = match notices.as_slice() {
                [] => None,
                [single] => Some(single.message.clone()),
                many => Some(many.iter().map(|n| format!("• {}", n.message)).collect::<Vec<_>>().join("\n")),
            };
            (sheet_id, "canvas.clipping_banner", why)
        }
        BottomBannerKind::GraphAdvisory { sheet_id, advisories } => {
            let format_adv = |a: &GraphAdvisoryNotice| match &a.suggestion {
                Some(s) => format!("{}\n→ {s}", a.message),
                None => a.message.clone(),
            };
            let why = match advisories.as_slice() {
                [] => None,
                [single] => Some(format_adv(single)),
                many => Some(many.iter().map(|a| format!("• {}", format_adv(a))).collect::<Vec<_>>().join("\n")),
            };
            (sheet_id, "canvas.advisory_banner", why)
        }
        BottomBannerKind::DataLinkedRegion { sheet_id, .. } => {
            (sheet_id, "canvas.linked_banner", Some(tr(locale, "banner.live_linked_hint").to_owned()))
        }
        BottomBannerKind::ExternalFileChanged { sheet_id, .. } => {
            (sheet_id, "canvas.external_changed_banner", Some(tr(locale, "banner.external_changed_hint").to_owned()))
        }
        BottomBannerKind::ProjectReopenRollup { sheet_id, rollup } => (sheet_id, "project.reopen_banner", Some(rollup.format_details(locale))),
    };

    let m = tokens.metrics;
    let plan = plan_bottom_banner_layout(ui.ctx(), app, kind, rect.width(), tokens);
    let action_items = collect_banner_action_items(app, kind, locale, plan.is_nl_result);
    let lead_icon = if is_warning_tone { crate::egui_shell::icons::IconId::WarningTriangle } else { crate::egui_shell::icons::IconId::InfoCircle };
    let banner_cmd = (wid_prefix == "result.diagnostic_banner").then_some("ui.result.inspectDiagnostics");

    let inner = Rect::from_min_max(pos2(rect.left() + 10.0, rect.top() + m.space_xs), pos2(rect.right() - m.space_md, rect.bottom() - m.space_xs));

    let paint_prose_row = |row: &mut egui::Ui, meta: &mut FrameInspectMeta| {
        let (lead_icon_rect, _) = row.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        crate::egui_shell::icons::paint_icon_at(
            row.painter(),
            lead_icon_rect.center(),
            15.0,
            lead_icon,
            crate::egui_shell::icons::IconWeight::Regular,
            border,
        );
        let lbl_resp = row.add_sized(
            [plan.text_wrap_w, plan.text_h],
            egui::Label::new(RichText::new(&summary).size(m.font_ui_body_pt).line_height(Some(m.line_height_ui_body_pt)).color(text_color))
                .wrap()
                .selectable(true),
        );
        let lbl_resp = crate::egui_shell::ui_kit::show_tooltip(&lbl_resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(&summary));
        meta.record_response(row, &lbl_resp, inspect_input(wid_prefix, "status", &summary, banner_cmd, None, enabled, ZLayer::FloatingOverlay));
    };

    let dismiss_lbl = if plan.is_nl_result {
        tr_or_fallback(locale, "results.banner.dismiss", "Dismiss")
    } else {
        tr_or_fallback(locale, "w5.banner.dismiss", "Dismiss")
    };
    let dismiss_wid = format!("{wid_prefix}.dismiss");
    let why_lbl = tr_or_fallback(locale, "results.banner.why", "Why?");
    let why_wid = format!("{wid_prefix}.why");
    let cmp_open = views.results_view.compare_horizontal_open_sheet.as_ref() == Some(sheet_id);
    let why_open = views.center_stage.banner_details_open.as_ref() == Some(sheet_id);

    let mut clicked_action: Option<BannerActionTag> = None;
    let mut clicked_why = false;
    let mut clicked_dismiss = false;

    let mut render_actions = |btns: &mut egui::Ui, meta: &mut FrameInspectMeta, reverse_order: bool| {
        let mut draw_item = |btns: &mut egui::Ui, meta: &mut FrameInspectMeta, item: &BannerActionItem<'_>| {
            let selected = item.tag == BannerActionTag::NlCompareHorizontal && cmp_open;
            if render_banner_action_btn(
                btns,
                tokens,
                meta,
                BannerBtnSpec {
                    widget_id: item.widget_id,
                    label: item.label,
                    command_id: item.command_id,
                    min_w: item.min_w,
                    selected,
                    rank: item.rank,
                },
                enabled,
            ) {
                clicked_action = Some(item.tag);
            }
        };
        if reverse_order {
            if render_banner_icon_btn(
                btns,
                tokens,
                meta,
                BannerIconBtnSpec {
                    widget_id: &dismiss_wid,
                    icon: crate::egui_shell::icons::IconId::X,
                    label: dismiss_lbl,
                    selected: false,
                    enabled,
                },
            ) {
                clicked_dismiss = true;
            }
            if plan.has_why_button
                && render_banner_icon_btn(
                    btns,
                    tokens,
                    meta,
                    BannerIconBtnSpec {
                        widget_id: &why_wid,
                        icon: crate::egui_shell::icons::IconId::Question,
                        label: why_lbl,
                        selected: why_open,
                        enabled,
                    },
                )
            {
                clicked_why = true;
            }
            for item in action_items.iter().rev() {
                draw_item(btns, meta, item);
            }
        } else {
            for item in &action_items {
                draw_item(btns, meta, item);
            }
            if plan.has_why_button
                && render_banner_icon_btn(
                    btns,
                    tokens,
                    meta,
                    BannerIconBtnSpec {
                        widget_id: &why_wid,
                        icon: crate::egui_shell::icons::IconId::Question,
                        label: why_lbl,
                        selected: why_open,
                        enabled,
                    },
                )
            {
                clicked_why = true;
            }
            if render_banner_icon_btn(
                btns,
                tokens,
                meta,
                BannerIconBtnSpec {
                    widget_id: &dismiss_wid,
                    icon: crate::egui_shell::icons::IconId::X,
                    label: dismiss_lbl,
                    selected: false,
                    enabled,
                },
            ) {
                clicked_dismiss = true;
            }
        }
    };

    if plan.stacked {
        let mut col_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::LEFT)));
        col_ui.set_clip_rect(rect);
        col_ui.spacing_mut().item_spacing = vec2(m.space_xs, m.space_xs);
        col_ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = m.space_xs;
            paint_prose_row(row, meta);
        });
        col_ui.horizontal_wrapped(|btns| {
            btns.spacing_mut().item_spacing = vec2(m.space_xs, m.space_xs);
            render_actions(btns, meta, false);
        });
    } else {
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
        bar_ui.set_clip_rect(rect);
        bar_ui.spacing_mut().item_spacing.x = m.space_xs;
        paint_prose_row(&mut bar_ui, meta);
        bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |btns| {
            btns.spacing_mut().item_spacing.x = m.space_xs;
            render_actions(btns, meta, true);
        });
    }

    if clicked_dismiss {
        dismiss_bottom_banner(views, kind, sheet_id, intents);
    } else if clicked_why {
        if views.results_view.compare_horizontal_open_sheet.as_ref() == Some(sheet_id) {
            views.results_view.compare_horizontal_open_sheet = None;
        }
        views.center_stage.banner_details_open = if why_open { None } else { Some(sheet_id.clone()) };
    } else if let Some(tag) = clicked_action {
        dispatch_banner_action(tag, app, views, kind, plan.has_interpret_entry, locale, intents);
    }

    if views.center_stage.banner_details_open.as_ref() == Some(sheet_id)
        && let Some(detail) = why_text
    {
        let line_count = detail.lines().count().max(1) as f32;
        let est_h = (52.0 + line_count * 18.0).min(240.0);
        let pop_w = (rect.width() - 16.0).clamp_or_lo(200.0, crate::egui_shell::ui_kit::PROSE_MAX_WIDTH_PT);
        let pop_rect = Rect::from_min_max(pos2(rect.left() + 8.0, (rect.top() - est_h).max(0.0)), pos2(rect.left() + 8.0 + pop_w, rect.top() - 2.0));
        if enabled {
            let close_wid = format!("{wid_prefix}.why_close");
            if crate::egui_shell::ui_kit::show_why_explanation_popup(
                ui.ctx(),
                tokens,
                meta,
                crate::egui_shell::ui_kit::WhyPopupSpec {
                    area_id: Id::unique(("center_stage_banner_why", sheet_id.as_str())),
                    close_widget_id: &close_wid,
                    pos: pop_rect.min,
                    width: pop_rect.width(),
                    summary: &summary,
                    detail: &detail,
                    border_color: border,
                    copy_label: tr(locale, "results.methods_copy"),
                    close_tooltip: tr_or_fallback(locale, "btn.close", "Close"),
                    order: Order::Foreground,
                },
            ) {
                views.center_stage.banner_details_open = None;
            }
        }
    }
    if plan.is_nl_result {
        render_horizontal_line_comparison_popup(ui, tokens, rect, (true, enabled), sheet_id, &mut views.results_view, meta);
    }
}

fn fit_range_axes_params(doc: &curvebook_doc::ProjectDocument, sheet_id: &SheetId) -> serde_json::Value {
    let mut params = json!({
        "sheet_id": sheet_id.as_str(),
        "x_axis": { "min": null, "max": null },
        "y_axis": { "min": null, "max": null }
    });
    if doc.graph_sheet(sheet_id).is_some_and(|gs| gs.spec.y2_axis.is_some())
        && let Some(obj) = params.as_object_mut()
    {
        obj.insert(String::from("y2_axis"), json!({ "min": null, "max": null }));
    }
    params
}

fn dismiss_bottom_banner(views: &mut EguiShellViewState, kind: &BottomBannerKind, sheet_id: &SheetId, intents: &mut PendingUiIntents) {
    if views.center_stage.banner_details_open.as_ref() == Some(sheet_id) {
        views.center_stage.banner_details_open = None;
    }
    if views.results_view.compare_horizontal_open_sheet.as_ref() == Some(sheet_id) {
        views.results_view.compare_horizontal_open_sheet = None;
    }
    if let BottomBannerKind::GraphAdvisory { sheet_id: adv_sheet, advisories } = kind {
        if let Some(first) = advisories.first() {
            intents.push_engine("graph.dismissAdvisory", json!({ "sheet_id": adv_sheet.as_str(), "code": first.code }));
        }
    } else if matches!(kind, BottomBannerKind::ExternalFileChanged { .. }) {
        intents.push(UiIntent::DismissExternalFileChanged);
    } else if matches!(kind, BottomBannerKind::ProjectReopenRollup { .. }) {
        views.center_stage.reopen_rollup_dismissed = true;
        intents.push(UiIntent::DismissReopenRollup);
    } else if let Some(key) = banner_dismiss_key(kind) {
        let entry = (sheet_id.clone(), key.clone());
        if !views.center_stage.dismissed_banner_keys.contains(&entry) {
            views.center_stage.dismissed_banner_keys.push(entry);
        }
        intents.push(UiIntent::DismissDiagnosticBanner { sheet_id: sheet_id.clone(), key });
    }
}

#[cfg(test)]
#[path = "bottom_banner_tests.rs"]
mod tests;
