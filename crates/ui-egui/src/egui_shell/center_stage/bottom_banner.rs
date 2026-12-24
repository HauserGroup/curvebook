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

struct BannerBtnSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    min_w: f32,
    rank: Option<crate::menus::ActionRank>,
}

fn render_banner_action_btn(btns: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: BannerBtnSpec<'_>, enabled: bool) -> bool {
    let m = tokens.metrics;
    let resp = btns.add_enabled(
        enabled,
        crate::egui_shell::ui_kit::egui_button(
            btns,
            RichText::new(spec.label).size(m.font_ui_small_pt),
            crate::egui_shell::ui_kit::ButtonRole::Secondary,
            false,
        )
        .min_size(vec2(spec.min_w, 22.0)),
    );
    let entry = inspect_input(spec.widget_id, "button", spec.label, spec.command_id, None, enabled, ZLayer::FloatingOverlay);
    if let Some(rank) = spec.rank {
        meta.record_ranked_response(btns, &resp, entry, rank);
    } else {
        meta.record_response(btns, &resp, entry);
    }
    resp.clicked() && enabled
}

fn render_banner_icon_btn(
    btns: &mut egui::Ui,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    icon: crate::egui_shell::icons::IconId,
    label: &str,
    selected: bool,
    enabled: bool,
) -> bool {
    let (_, alloc) = btns.allocate_exact_size(vec2(24.0, 24.0), if enabled { Sense::click() } else { Sense::hover() });
    let resp = crate::egui_shell::ui_kit::paint_icon_button_state(btns, alloc, icon, label, label, selected, enabled);
    meta.record_response(btns, &resp, inspect_input(widget_id, "button", label, None, None, enabled, ZLayer::FloatingOverlay));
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

fn bottom_banner_text_reserve(app: &UiApp, kind: &BottomBannerKind) -> (bool, f32) {
    let is_nl_result = match kind {
        BottomBannerKind::ResultDiagnostic { sheet_id, .. } => {
            app.document().result_sheet(sheet_id).is_some_and(|rs| matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::NonlinearRegression(_)))
        }
        _ => false,
    };
    let text_reserve = if is_nl_result {
        345.0
    } else if matches!(kind, BottomBannerKind::ProjectReopenRollup { .. }) {
        370.0
    } else if matches!(kind, BottomBannerKind::DataLinkedRegion { has_external: true, .. }) {
        335.0
    } else if matches!(kind, BottomBannerKind::ExternalFileChanged { .. }) {
        235.0
    } else {
        195.0
    };
    (is_nl_result, text_reserve)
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
    let (_, text_reserve) = bottom_banner_text_reserve(app, kind);
    let inner_w = (stage_w_pt - 18.0).max(120.0);
    let text_budget = (inner_w - 22.0 - text_reserve).max(90.0);
    let summary = bottom_banner_summary_text(app, kind);
    let font = egui::FontId::proportional(tokens.metrics.font_ui_body_pt);
    let text_h = ctx.fonts_mut(|f| f.layout(summary, font, tokens.text_primary, text_budget).size().y);
    let min_h = super::BOTTOM_BANNER_HEIGHT_PT.clamp_or_lo(28.0, 36.0);
    (text_h + 12.0).ceil().clamp_or_lo(min_h, 68.0)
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
    // Leading 3 pt semantic accent stripe for instant warning vs. info recognition.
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

    let inner = Rect::from_min_max(pos2(rect.left() + 10.0, rect.top() + 3.0), pos2(rect.right() - 8.0, rect.bottom() - 3.0));
    let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    bar_ui.set_clip_rect(rect);
    bar_ui.spacing_mut().item_spacing.x = 6.0;

    let (lead_icon_rect, _) = bar_ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    let lead_icon = if is_warning_tone { crate::egui_shell::icons::IconId::WarningTriangle } else { crate::egui_shell::icons::IconId::InfoCircle };
    crate::egui_shell::icons::paint_icon_at(
        bar_ui.painter(),
        lead_icon_rect.center(),
        15.0,
        lead_icon,
        crate::egui_shell::icons::IconWeight::Regular,
        border,
    );

    let (is_nl_result, text_reserve) = bottom_banner_text_reserve(app, kind);
    let has_interpret_entry = match kind {
        BottomBannerKind::ResultDiagnostic { sheet_id, banner } => {
            !is_nl_result && app.document().result_sheet(sheet_id).is_some_and(|rs| rs.checklist.iter().any(|c| c.status == banner.severity))
        }
        _ => false,
    };

    let text_budget = (inner.width() - 22.0 - text_reserve).max(90.0);
    let lbl_resp = bar_ui.add_sized(
        [text_budget, inner.height()],
        egui::Label::new(RichText::new(&summary).size(tokens.metrics.font_ui_body_pt).color(text_color)).wrap().selectable(true),
    );
    let lbl_resp = crate::egui_shell::ui_kit::show_tooltip(&lbl_resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(&summary));
    let banner_cmd = (wid_prefix == "result.diagnostic_banner").then_some("ui.result.inspectDiagnostics");
    meta.record_response(&bar_ui, &lbl_resp, inspect_input(wid_prefix, "status", &summary, banner_cmd, None, enabled, ZLayer::FloatingOverlay));

    bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |btns| {
        btns.spacing_mut().item_spacing.x = 6.0;
        let dismiss_lbl = if is_nl_result {
            tr_or_fallback(locale, "results.banner.dismiss", "Dismiss")
        } else {
            tr_or_fallback(locale, "w5.banner.dismiss", "Dismiss")
        };
        let dismiss_wid = format!("{wid_prefix}.dismiss");
        if render_banner_icon_btn(btns, meta, &dismiss_wid, crate::egui_shell::icons::IconId::X, dismiss_lbl, false, enabled) {
            dismiss_bottom_banner(views, kind, sheet_id, intents);
        }

        if why_text.is_some() && !has_interpret_entry {
            let why_open = views.center_stage.banner_details_open.as_ref() == Some(sheet_id);
            let why_lbl = tr_or_fallback(locale, "results.banner.why", "Why?");
            let why_wid = format!("{wid_prefix}.why");
            if render_banner_icon_btn(btns, meta, &why_wid, crate::egui_shell::icons::IconId::Question, why_lbl, why_open, enabled) {
                if views.results_view.compare_horizontal_open_sheet.as_ref() == Some(sheet_id) {
                    views.results_view.compare_horizontal_open_sheet = None;
                }
                views.center_stage.banner_details_open = if why_open { None } else { Some(sheet_id.clone()) };
            }
        }

        match kind {
            BottomBannerKind::ResultDiagnostic { sheet_id, banner } => {
                if is_nl_result {
                    let cmp_lbl = tr_or_fallback(locale, "results.banner.compare_horizontal", "Compare vs. Horizontal Line");
                    if render_banner_action_btn(
                        btns,
                        tokens,
                        meta,
                        BannerBtnSpec {
                            widget_id: "result.diagnostic_banner.compare_horizontal",
                            label: cmp_lbl,
                            command_id: None,
                            min_w: 136.0,
                            rank: None,
                        },
                        enabled,
                    ) {
                        if views.center_stage.banner_details_open.as_ref() == Some(sheet_id) {
                            views.center_stage.banner_details_open = None;
                        }
                        trigger_horizontal_line_comparison(app.document(), app.mutation_seq(), sheet_id, &mut views.results_view, locale);
                    }

                    let constraints_lbl = tr_or_fallback(locale, "results.banner.constraints", "Constraints");
                    if render_banner_action_btn(
                        btns,
                        tokens,
                        meta,
                        BannerBtnSpec {
                            widget_id: "result.diagnostic_banner.constraints",
                            label: constraints_lbl,
                            command_id: Some("ui.editParams.open"),
                            min_w: 68.0,
                            rank: Some(crate::menus::ActionRank::Secondary),
                        },
                        enabled,
                    ) {
                        intents.push_ui("ui.editParams.open", json!({ "sheet_id": sheet_id.as_str(), "tab": "constraints" }));
                    }
                } else {
                    let insp_lbl = tr_or_fallback(locale, "w5.banner.inspect", "Inspect Details");
                    if render_banner_action_btn(
                        btns,
                        tokens,
                        meta,
                        BannerBtnSpec {
                            widget_id: "result.diagnostic_banner.inspect",
                            label: insp_lbl,
                            command_id: Some("ui.result.inspectDiagnostics"),
                            min_w: 80.0,
                            rank: None,
                        },
                        enabled,
                    ) {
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
                }
            }
            BottomBannerKind::GraphClipping { sheet_id, show_fit_range, .. } => {
                if *show_fit_range {
                    let fit_lbl = tr(locale, "banner.fit_range");
                    if render_banner_action_btn(
                        btns,
                        tokens,
                        meta,
                        BannerBtnSpec {
                            widget_id: "canvas.clipping_banner.fit_range",
                            label: fit_lbl,
                            command_id: Some("graph.setAxes"),
                            min_w: 62.0,
                            rank: None,
                        },
                        enabled,
                    ) {
                        let mut params = json!({
                            "sheet_id": sheet_id.as_str(),
                            "x_axis": { "min": null, "max": null },
                            "y_axis": { "min": null, "max": null }
                        });
                        if app.document().graph_sheet(sheet_id).is_some_and(|gs| gs.spec.y2_axis.is_some())
                            && let Some(obj) = params.as_object_mut()
                        {
                            obj.insert(String::from("y2_axis"), json!({ "min": null, "max": null }));
                        }
                        intents.push_engine("graph.setAxes", params);
                    }
                }
            }
            BottomBannerKind::GraphAdvisory { .. } => {}
            BottomBannerKind::DataLinkedRegion { sheet_id, upstream_id, has_external, has_unauthorized_external, .. } => {
                let unlink_lbl = tr(locale, "banner.unlink_to_edit");
                if render_banner_action_btn(
                    btns,
                    tokens,
                    meta,
                    BannerBtnSpec {
                        widget_id: "canvas.linked_banner.unlink",
                        label: unlink_lbl,
                        command_id: Some("table.clearCells"),
                        min_w: 80.0,
                        rank: None,
                    },
                    enabled,
                ) {
                    intents.push_engine("table.clearCells", json!({ "sheet_id": sheet_id.as_str(), "cells": [], "unlink": true }));
                }

                if *has_external {
                    let relink_lbl = tr(locale, "banner.linked.relink");
                    if render_banner_action_btn(
                        btns,
                        tokens,
                        meta,
                        BannerBtnSpec {
                            widget_id: "canvas.linked_banner.relink",
                            label: relink_lbl,
                            command_id: Some("ui.links.relinkExternal"),
                            min_w: 68.0,
                            rank: None,
                        },
                        enabled,
                    ) {
                        intents.push_ui("ui.links.relinkExternal", json!({ "sheet_id": sheet_id.as_str() }));
                    }

                    if *has_unauthorized_external {
                        let auth_lbl = tr(locale, "dialog.external_links.btn_authorize_refresh");
                        if render_banner_action_btn(
                            btns,
                            tokens,
                            meta,
                            BannerBtnSpec {
                                widget_id: "canvas.linked_banner.authorize",
                                label: auth_lbl,
                                command_id: Some("ui.links.authorizeExternal"),
                                min_w: 112.0,
                                rank: Some(crate::menus::ActionRank::Primary),
                            },
                            enabled,
                        ) {
                            intents.push_ui("ui.links.authorizeExternal", json!({}));
                        }
                    } else {
                        let refresh_lbl = tr(locale, "banner.linked.refresh");
                        if render_banner_action_btn(
                            btns,
                            tokens,
                            meta,
                            BannerBtnSpec {
                                widget_id: "canvas.linked_banner.refresh",
                                label: refresh_lbl,
                                command_id: Some("ui.links.refreshExternal"),
                                min_w: 68.0,
                                rank: Some(crate::menus::ActionRank::Primary),
                            },
                            enabled,
                        ) {
                            intents.push_ui("ui.links.refreshExternal", json!({}));
                        }
                    }
                }

                if let Some(up_id) = upstream_id {
                    let goto_lbl = tr(locale, "banner.go_to_source");
                    if render_banner_action_btn(
                        btns,
                        tokens,
                        meta,
                        BannerBtnSpec {
                            widget_id: "canvas.linked_banner.goto_source",
                            label: goto_lbl,
                            command_id: Some("sheet.select"),
                            min_w: 76.0,
                            rank: None,
                        },
                        enabled,
                    ) {
                        intents.push_engine("sheet.select", json!({ "sheet_id": up_id.as_str() }));
                    }
                }
            }
            BottomBannerKind::ExternalFileChanged { .. } => {
                let refresh_lbl = tr(locale, "banner.external_changed.refresh_now");
                if render_banner_action_btn(
                    btns,
                    tokens,
                    meta,
                    BannerBtnSpec {
                        widget_id: "canvas.external_changed_banner.refresh",
                        label: refresh_lbl,
                        command_id: Some("ui.links.refreshExternal"),
                        min_w: 92.0,
                        rank: Some(crate::menus::ActionRank::Primary),
                    },
                    enabled,
                ) {
                    intents.push_ui("ui.links.refreshExternal", json!({}));
                }
            }
            BottomBannerKind::ProjectReopenRollup { rollup, .. } => {
                let has_unauth = !crate::egui_shell::app_modals::external_links::collect_unauthorized_external_links(app).is_empty();
                render_reopen_rollup_actions(btns, tokens, meta, rollup, has_unauth, enabled, intents);
            }
        }
    });

    if views.center_stage.banner_details_open.as_ref() == Some(sheet_id)
        && let Some(detail) = why_text
    {
        let line_count = detail.lines().count().max(1) as f32;
        let est_h = (52.0 + line_count * 18.0).min(240.0);
        let pop_rect = Rect::from_min_max(
            pos2(rect.left() + 8.0, (rect.top() - est_h).max(0.0)),
            pos2((rect.right() - 8.0).max(rect.left() + 200.0), rect.top() - 2.0),
        );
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
    if is_nl_result {
        render_horizontal_line_comparison_popup(ui, tokens, rect, (true, enabled), sheet_id, &mut views.results_view, meta);
    }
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

fn render_reopen_rollup_actions(
    btns: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    rollup: &ProjectReopenRollup,
    has_unauthorized_external: bool,
    enabled: bool,
    intents: &mut PendingUiIntents,
) {
    let locale = tokens.locale;
    if has_unauthorized_external {
        let auth_lbl = tr(locale, "dialog.external_links.btn_authorize_refresh");
        if render_banner_action_btn(
            btns,
            tokens,
            meta,
            BannerBtnSpec {
                widget_id: "project.reopen_banner.authorize_external",
                label: auth_lbl,
                command_id: Some("ui.links.authorizeExternal"),
                min_w: 112.0,
                rank: Some(crate::menus::ActionRank::Primary),
            },
            enabled,
        ) {
            intents.push_ui("ui.links.authorizeExternal", json!({}));
        }
    }
    if !rollup.stale_results.is_empty() {
        let recalc_lbl = tr(locale, "banner.reopen.recalculate_all");
        if render_banner_action_btn(
            btns,
            tokens,
            meta,
            BannerBtnSpec {
                widget_id: "project.reopen_banner.recalculate",
                label: recalc_lbl,
                command_id: Some("project.recalculate"),
                min_w: 112.0,
                rank: Some(crate::menus::ActionRank::Primary),
            },
            enabled,
        ) {
            intents.push_engine("project.recalculate", json!({}));
        }
    }
    if let Some(target_id) = rollup.primary_jump_target() {
        let jump_lbl =
            if !rollup.stale_results.is_empty() { tr(locale, "banner.reopen.jump_to_stale") } else { tr(locale, "banner.reopen.jump_to_link") };
        if render_banner_action_btn(
            btns,
            tokens,
            meta,
            BannerBtnSpec { widget_id: "project.reopen_banner.jump", label: jump_lbl, command_id: Some("sheet.select"), min_w: 88.0, rank: None },
            enabled,
        ) {
            intents.push_engine("sheet.select", json!({ "sheet_id": target_id.as_str() }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::quiet_result_note_text;

    #[test]
    fn quiet_result_note_text_strips_lecturing_exclamations_and_prescriptions() {
        let factual = "The control's own variation isn't in this test. Comparing with the control directly would include it.";
        assert_eq!(quiet_result_note_text(factual, "Control normalisation"), factual);

        let exclaim = "Residuals deviate from normality!";
        let quiet = quiet_result_note_text(exclaim, "Normality");
        assert!(!quiet.contains('!') && quiet.contains("Residuals deviate from normality"));

        for lecturing in [
            "You should switch to another method.",
            "Be careful when interpreting this result!",
            "Use nonparametric testing instead.",
            "Use Spearman correlation here.",
        ] {
            let out = quiet_result_note_text(lecturing, "Assumption check");
            let lower = out.to_ascii_lowercase();
            assert!(
                !out.contains('!')
                    && !lower.contains("you should")
                    && !lower.contains("be careful")
                    && !lower.contains("nonparametric")
                    && !lower.contains("spearman"),
                "lecturing/prescriptive text leaked: {out}"
            );
        }
    }

    #[test]
    fn cb_1330_reopen_rollup_cache_reuses_arc_and_invalidates_on_mutation_seq() {
        use std::sync::Arc;

        let mut app = super::UiApp::new();
        let ctx = egui::Context::default();
        let mut r1 = Arc::new(super::ProjectReopenRollup::default());
        let mut r2 = Arc::clone(&r1);
        let mut out = ctx.run_ui(egui::RawInput::default(), |_ui| {
            r1 = super::cached_project_reopen_rollup(&ctx, &app);
            r2 = super::cached_project_reopen_rollup(&ctx, &app);
        });
        out.textures_delta.clear();
        assert!(Arc::ptr_eq(&r1, &r2), "steady frames must reuse cached Arc<ProjectReopenRollup>");

        let seq_before = app.mutation_seq();
        let res = app
            .execute_command("sheet.createData", serde_json::json!({ "sheet_id": "added-1", "title": "Added", "kind": "xy", "rows": 3, "cols": 1 }));
        assert!(res.is_ok(), "sheet.createData failed: {res:?}");
        assert_ne!(seq_before, app.mutation_seq());
        let mut r3 = Arc::clone(&r2);
        let mut out2 = ctx.run_ui(egui::RawInput::default(), |_ui| {
            r3 = super::cached_project_reopen_rollup(&ctx, &app);
        });
        out2.textures_delta.clear();
        assert!(!Arc::ptr_eq(&r2, &r3), "mutation_seq change must invalidate CachedProjectReopenRollup");
    }

    #[test]
    fn cb_1871_dismissing_one_banner_allows_later_different_warning_on_same_sheet() {
        let mut app = super::UiApp::new();
        let views = super::EguiShellViewState::default();
        let sid = super::SheetId::new("res-1");
        let mild = super::AssumptionDiagnosticBanner {
            source_result_id: sid.clone(),
            severity: curvebook_doc::ChecklistStatus::Info,
            summary: String::from("Small sample size (n=4)"),
            diagnostic_metric: None,
            limitation_note: String::from("Normality check has low power."),
            detail_tab_ids: Vec::new(),
        };
        let severe = super::AssumptionDiagnosticBanner {
            source_result_id: sid.clone(),
            severity: curvebook_doc::ChecklistStatus::Violated,
            summary: String::from("Ambiguous nonlinear fit"),
            diagnostic_metric: None,
            limitation_note: String::from("Bounds did not close."),
            detail_tab_ids: Vec::new(),
        };
        let mild_key = super::result_diagnostic_banner_key(&mild);
        let severe_key = super::result_diagnostic_banner_key(&severe);
        app.egui_views.center_stage.dismissed_banner_keys.push((sid.clone(), mild_key.clone()));
        assert!(super::is_banner_dismissed(&views, &app, &sid, &mild_key), "dismissed message must stay hidden");
        assert!(!super::is_banner_dismissed(&views, &app, &sid, &severe_key), "CB-1871: a different warning on the same sheet must appear");
    }

    #[test]
    fn cb_1891_fit_range_resets_y2_axis_when_present() {
        let mut app = super::UiApp::new();
        app.execute_command(
            "sheet.createData",
            serde_json::json!({ "sheet_id": "ds-1", "title": "D", "kind": "xy", "rows": 3, "cols": 2, "auto_graph": true }),
        )
        .expect("create data");
        let gid = app.document().graph_sheets[0].id.clone();
        app.execute_command(
            "graph.setAxes",
            serde_json::json!({
                "sheet_id": gid.as_str(),
                "x_axis": { "min": 0.0, "max": 1.0 },
                "y_axis": { "min": 0.0, "max": 1.0 },
                "y2_axis": { "title": "Right Y", "min": 10.0, "max": 20.0 }
            }),
        )
        .expect("set manual x/y/y2 bounds");

        let mut views = super::EguiShellViewState::default();
        let mut meta = super::FrameInspectMeta::default();
        let mut intents = super::PendingUiIntents::default();
        let tokens = super::Tokens::default();
        let kind = super::BottomBannerKind::GraphClipping {
            sheet_id: gid.clone(),
            count: 1,
            notices: vec![super::GraphBannerNotice { code: String::from("data_clipped"), message: String::from("Points outside range") }],
            show_fit_range: true,
        };
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 32.0));
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 200.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            super::render_bottom_banner(
                ui,
                &app,
                &mut views,
                super::BottomBannerSpec { kind: &kind, rect, tokens: &tokens, enabled: true },
                &mut meta,
                &mut intents,
            );
        });
        out.textures_delta.clear();
        let btn_pos = meta.find_by_widget_id("canvas.clipping_banner.fit_range").expect("fit_range btn").clipped_rect.center();
        let mut intents2 = super::PendingUiIntents::default();
        for pressed in [true, false] {
            let mut input = raw.clone();
            input.events.push(egui::Event::PointerMoved(btn_pos));
            input.events.push(egui::Event::PointerButton {
                pos: btn_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let mut o = ctx.run_ui(input, |ui| {
                super::render_bottom_banner(
                    ui,
                    &app,
                    &mut views,
                    super::BottomBannerSpec { kind: &kind, rect, tokens: &tokens, enabled: true },
                    &mut super::FrameInspectMeta::default(),
                    &mut intents2,
                );
            });
            o.textures_delta.clear();
        }
        intents2.commit_if_settled(&mut app, false).expect("commit fit range");
        let gs = app.document().graph_sheet(&gid).unwrap();
        let y2 = gs.spec.y2_axis.as_ref().expect("y2_axis still present");
        assert!(y2.segments.iter().all(|s| s.min.is_none() && s.max.is_none()), "CB-1891: Fit Range must reset y2_axis bounds: {:?}", y2.segments);
    }
}
