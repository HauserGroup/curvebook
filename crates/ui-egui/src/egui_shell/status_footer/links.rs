//! Active sheet provenance, [`LinkedDataRegion`] health summaries, and project-wide
//! reopen stale/change rollups for footer telemetry and banners (`R36.10`, `DP6`).

use curvebook_doc::{DataSheet, LinkBorderColor, LinkSource, LinkedDataRegion, ProjectDocument, ResultStatus, SheetId};
use egui::Color32;

use crate::UiApp;
use crate::egui_shell::{Tokens, doc_sheet_title};
use crate::tr;

/// Project-wide stale-result and linked-source change rollup surfaced on project reopen (`R36.10`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ProjectReopenRollup {
    /// Stale (`Dirty` or `ImportedStale`) result sheets: `(sheet_id, title)`.
    pub stale_results: Vec<(SheetId, String)>,
    /// Data sheets with linked-source conflicts, broken upstreams, or external file links: `(sheet_id, title)`.
    pub linked_changes: Vec<(SheetId, String)>,
}

impl ProjectReopenRollup {
    /// Whether there are neither stale results nor linked-source updates to report.
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.stale_results.is_empty() && self.linked_changes.is_empty()
    }

    /// Primary target sheet for the banner's Jump action (stale result first, then linked data sheet).
    #[must_use]
    pub(crate) fn primary_jump_target(&self) -> Option<&SheetId> {
        self.stale_results.first().or_else(|| self.linked_changes.first()).map(|(id, _)| id)
    }

    /// Format a quiet, localized one-line rollup summary for the bottom banner and `#459` notice history.
    #[must_use]
    pub(crate) fn format_summary(&self, locale: &str) -> String {
        let stale = self.stale_results.len();
        let links = self.linked_changes.len();
        let mut parts = Vec::with_capacity(2);
        if stale == 1 {
            parts.push(tr(locale, "banner.reopen.stale_one").to_owned());
        } else if stale > 1 {
            parts.push(tr(locale, "banner.reopen.stale_many").replace("{n}", &stale.to_string()));
        }
        if links == 1 {
            parts.push(tr(locale, "banner.reopen.links_one").to_owned());
        } else if links > 1 {
            parts.push(tr(locale, "banner.reopen.links_many").replace("{n}", &links.to_string()));
        }
        if parts.is_empty() {
            return String::new();
        }
        tr(locale, "banner.reopen.prefix").replace("{details}", &parts.join(", "))
    }

    /// Format the expandable `[?]` details list naming affected sheets.
    #[must_use]
    pub(crate) fn format_details(&self, locale: &str) -> String {
        let mut sections = Vec::with_capacity(2);
        if !self.stale_results.is_empty() {
            let mut lines = Vec::with_capacity(self.stale_results.len() + 1);
            lines.push(tr(locale, "banner.reopen.details_stale_heading").to_owned());
            for (_, title) in self.stale_results.iter().take(8) {
                lines.push(format!("• {title}"));
            }
            if let Some(extra) = self.stale_results.len().checked_sub(8)
                && extra > 0
            {
                lines.push(format!("+{extra}"));
            }
            sections.push(lines.join("\n"));
        }
        if !self.linked_changes.is_empty() {
            let mut lines = Vec::with_capacity(self.linked_changes.len() + 1);
            lines.push(tr(locale, "banner.reopen.details_links_heading").to_owned());
            for (_, title) in self.linked_changes.iter().take(8) {
                lines.push(format!("• {title}"));
            }
            if let Some(extra) = self.linked_changes.len().checked_sub(8)
                && extra > 0
            {
                lines.push(format!("+{extra}"));
            }
            sections.push(lines.join("\n"));
        }
        sections.join("\n\n")
    }
}

fn external_linked_region_changed(app: &UiApp, reg: &LinkedDataRegion) -> bool {
    // A project can name any file: never open one for comparison before the user has allowed it.
    if !reg.spec.source.is_external() || !crate::egui_shell::app_modals::is_external_link_authorized(app, &reg.spec.source) {
        return false;
    }
    let Some(resolved) = crate::egui_shell::app_modals::external_links::resolve_external_link_display_path(app, &reg.spec.source) else {
        return false;
    };
    let resolved_path = std::path::Path::new(&resolved);
    if app.external_link_watch.0.changed.iter().any(|p| curvebook_platform::fs::paths_refer_to_same_file(p, resolved_path)) {
        return true;
    }
    let Ok(valid_path) = app.session().path_policy().resolve_read_path(&resolved, "linked source") else {
        return false;
    };
    let Some(expected) = reg.source_digest.as_deref().filter(|s| !s.is_empty()) else {
        return false;
    };
    match curvebook_platform::fs::FileFingerprint::capture(&valid_path) {
        Ok(Some(fp)) => {
            let current_hex = curvebook_platform::sha256::digest_to_hex(&fp.sha256);
            !current_hex.starts_with(expected)
        }
        Ok(None) | Err(_) => true,
    }
}

/// Collect project-wide stale result sheets and data sheets with linked-source updates/issues.
#[must_use]
pub(crate) fn collect_project_reopen_rollup(app: &UiApp) -> ProjectReopenRollup {
    let doc = app.document();
    let stale_results = doc
        .result_sheets
        .iter()
        .filter(|rs| matches!(rs.status, ResultStatus::Dirty | ResultStatus::ImportedStale | ResultStatus::FrozenStale))
        .map(|rs| (rs.id.clone(), rs.title().to_owned()))
        .collect();

    let mut linked_changes = Vec::new();
    for ds in &doc.data_sheets {
        let has_notable_link = ds.linked_regions.iter().any(|reg| {
            crate::egui_shell::data_grid::linked_region_issue(doc, reg).is_some()
                || (!matches!(reg.spec.source, LinkSource::Clipboard | LinkSource::InternalSheet { .. }) && external_linked_region_changed(app, reg))
        });
        if has_notable_link {
            linked_changes.push((ds.id.clone(), ds.title.clone()));
        }
    }

    ProjectReopenRollup { stale_results, linked_changes }
}

/// Inspect active sheet provenance / [`LinkedDataRegion`] health for footer telemetry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinkHealthSummary {
    pub(super) badge_text: String,
    pub(super) tooltip: String,
    pub(super) accent: Color32,
    pub(super) broken: bool,
    pub(super) upstream_links: Vec<(String, String, Option<SheetId>, Color32)>,
}

pub(super) fn non_blue_text_color(color: Color32, tokens: &Tokens) -> Option<Color32> {
    (color != tokens.link_blue && color != tokens.accent).then_some(color)
}

pub(super) fn summarize_sheet_links(app: &UiApp, focused_sheet_id: Option<&SheetId>, tokens: &Tokens) -> Option<LinkHealthSummary> {
    let doc = app.document();
    let loc = tokens.locale;
    let active_id = focused_sheet_id?;
    if let Some(ds) = doc.data_sheet(active_id)
        && !ds.linked_regions.is_empty()
    {
        return Some(build_data_links_summary(doc, ds, tokens));
    }
    if let Some(rs) = doc.result_sheet(active_id) {
        let (accent, status_tag) = match rs.status {
            ResultStatus::UpToDate if rs.frozen => (tokens.link_blue, tr(loc, "nav.frozen_badge")),
            ResultStatus::UpToDate => (tokens.link_green, tr(loc, "status.link.synced")),
            ResultStatus::Dirty => (tokens.stale, tr(loc, "status.link.dirty")),
            ResultStatus::Imported => (tokens.link_blue, tr(loc, "status.link.imported")),
            ResultStatus::ImportedStale => (tokens.stale, tr(loc, "status.link.imported_stale")),
            ResultStatus::FrozenStale => (tokens.stale, tr(loc, "status.link.frozen_stale")),
            ResultStatus::Failed { .. } => (tokens.link_red, tr(loc, "status.link.error")),
        };
        if let Some(src_id) = rs.analysis.source_sheet_id.as_ref() {
            let src_title = doc_sheet_title(doc, src_id).unwrap_or_else(|| src_id.as_str()).to_owned();
            let missing = doc.sheet_section(src_id).is_none();
            let link_accent = if missing { tokens.link_red } else { accent };
            let badge_text = if missing {
                tr(loc, "status.link.broken_single").replace("{title}", &src_title)
            } else if src_title == rs.title() {
                tr(loc, "status.link.source_data").to_owned()
            } else {
                src_title.clone()
            };
            let status_word = if missing { tr(loc, "status.link.missing") } else { status_tag };
            let tooltip = if missing {
                tr(loc, "status.link.primary_source_missing").replace("{title}", &src_title)
            } else {
                tr(loc, "status.link.upstream_source").replace("{title}", &src_title).replace("{status}", status_tag)
            };
            return Some(LinkHealthSummary {
                badge_text,
                tooltip,
                accent: link_accent,
                broken: matches!(rs.status, ResultStatus::Failed { .. }) || missing,
                upstream_links: vec![(src_title, String::from(status_word), (!missing).then_some(src_id.clone()), link_accent)],
            });
        }
        let tooltip = tr(loc, "status.link.result_unlinked").replace("{status}", status_tag);
        return Some(LinkHealthSummary {
            badge_text: String::from(status_tag),
            tooltip,
            accent,
            broken: matches!(rs.status, ResultStatus::Failed { .. }),
            upstream_links: Vec::new(),
        });
    }
    if let Some(gs) = doc.graph_sheet(active_id) {
        let src_id = &gs.spec.primary_source_sheet_id;
        let src_title = doc_sheet_title(doc, src_id).unwrap_or_else(|| src_id.as_str()).to_owned();
        let missing = doc.sheet_section(src_id).is_none();
        let accent = if missing { tokens.link_red } else { tokens.link_blue };
        let badge_text = if missing {
            tr(loc, "status.link.broken_single").replace("{title}", &src_title)
        } else if src_title == gs.title {
            tr(loc, "status.link.source_data").to_owned()
        } else {
            src_title.clone()
        };
        let tooltip = if missing {
            tr(loc, "status.link.primary_source_missing").replace("{title}", &src_title)
        } else {
            tr(loc, "status.link.primary_source").replace("{title}", &src_title)
        };
        let status_word = if missing { tr(loc, "status.link.missing") } else { tr(loc, "status.link.linked") };
        return Some(LinkHealthSummary {
            badge_text,
            tooltip,
            accent,
            broken: missing,
            upstream_links: vec![(src_title, String::from(status_word), (!missing).then_some(src_id.clone()), accent)],
        });
    }
    None
}

fn link_border_color(region: &LinkedDataRegion, doc: &ProjectDocument, tokens: &Tokens) -> (Color32, &'static str) {
    let loc = tokens.locale;
    if region.provenance_summary.starts_with("[Conflict] ") {
        return (tokens.link_red, tr(loc, "status.link.refresh_conflict"));
    }
    if region.provenance_summary.starts_with("[Unavailable] ") {
        return (tokens.link_red, tr(loc, "status.link.upstream_unavailable"));
    }
    if let Some(up_id) = region.spec.source.upstream_sheet_id() {
        if let Some(rs) = doc.result_sheet(up_id)
            && matches!(rs.status, ResultStatus::Failed { .. })
        {
            return (tokens.link_red, tr(loc, "status.link.upstream_failed"));
        }
        if doc.sheet_section(up_id).is_none() {
            return (tokens.link_red, tr(loc, "status.link.upstream_missing"));
        }
    }
    match region.border_color() {
        Some(LinkBorderColor::Green) => (tokens.link_green, tr(loc, "status.link.transform_result")),
        Some(LinkBorderColor::Red) => (tokens.link_red, tr(loc, "status.link.terminal_result")),
        Some(LinkBorderColor::Blue) => (tokens.link_blue, tr(loc, "status.link.linked_sheet")),
        Some(LinkBorderColor::Charcoal) | None => (tokens.text_muted, tr(loc, "status.link.external")),
    }
}

fn build_data_links_summary(doc: &ProjectDocument, ds: &DataSheet, tokens: &Tokens) -> LinkHealthSummary {
    let mut has_conflict = false;
    let mut has_broken = false;
    let mut has_green = false;
    let mut has_blue = false;
    let mut has_red = false;
    let mut conflict_count = 0usize;
    let mut broken_count = 0usize;
    let mut upstream_links = Vec::with_capacity(ds.linked_regions.len());

    for reg in &ds.linked_regions {
        let (clr, status_lbl) = link_border_color(reg, doc, tokens);
        let issue = crate::egui_shell::data_grid::linked_region_issue(doc, reg);
        match issue {
            Some(crate::egui_shell::data_grid::LinkedRegionIssue::Conflict) => {
                has_conflict = true;
                has_broken = true;
                conflict_count += 1;
                broken_count += 1;
            }
            Some(crate::egui_shell::data_grid::LinkedRegionIssue::Broken) => {
                has_broken = true;
                broken_count += 1;
            }
            None if clr == tokens.link_green => has_green = true,
            None if clr == tokens.link_blue => has_blue = true,
            None if clr == tokens.link_red => has_red = true,
            None => {}
        }
        let up_id = reg.spec.source.upstream_sheet_id().cloned();
        let up_label = up_id.as_ref().and_then(|sid| doc_sheet_title(doc, sid)).map_or_else(
            || match &reg.spec.source {
                LinkSource::ExternalXlsx { path, .. } | LinkSource::ExternalDelimitedFile { path, .. } => {
                    path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(path.as_str()).to_owned()
                }
                _ => reg.provenance_summary.clone(),
            },
            str::to_owned,
        );
        upstream_links.push((up_label, String::from(status_lbl), up_id, clr));
    }

    let accent = if has_broken || has_red {
        tokens.link_red
    } else if has_green {
        tokens.link_green
    } else if has_blue {
        tokens.link_blue
    } else {
        tokens.text_muted
    };
    let loc = tokens.locale;
    let n = ds.linked_regions.len();
    let badge_text = if n == 1 {
        let first = upstream_links.first().map_or("Link", |(t, _, _, _)| t.as_str());
        if has_conflict {
            tr(loc, "status.link.conflict_single").replace("{title}", first)
        } else if has_broken {
            tr(loc, "status.link.broken_single").replace("{title}", first)
        } else if first == ds.title {
            tr(loc, "status.link.linked_source").to_owned()
        } else {
            first.to_owned()
        }
    } else if has_conflict {
        tr(loc, "status.link.conflict_count").replace("{count}", &conflict_count.to_string()).replace("{total}", &n.to_string())
    } else if has_broken {
        tr(loc, "status.link.broken_count").replace("{count}", &broken_count.to_string()).replace("{total}", &n.to_string())
    } else {
        tr(loc, "status.link.count").replace("{count}", &n.to_string())
    };
    let tooltip = upstream_links.iter().map(|(name, st, _, _)| format!("{name} ({st})")).collect::<Vec<_>>().join(" • ");
    LinkHealthSummary { badge_text, tooltip, accent, broken: has_broken || has_red, upstream_links }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ProjectDocument, ResultSheet, SheetId};
    use curvebook_engine::Session;

    use super::summarize_sheet_links;
    use crate::UiApp;
    use crate::egui_shell::tokens::Tokens;

    #[test]
    fn result_sheet_missing_upstream_source_flags_broken_and_disables_navigation() {
        let mut doc = ProjectDocument::new("Missing Upstream").unwrap();
        let rs_id = SheetId::new("res-orphan");
        let missing_src = SheetId::new("ds-deleted");
        let spec = AnalysisSpec::new(rs_id.as_str(), missing_src.as_str(), AnalysisKind::DescriptiveStats(Default::default())).unwrap();
        doc.result_sheets.push(ResultSheet::new(spec).unwrap());
        let app = UiApp::from_session(Session::from_document(doc));
        let tokens = Tokens::for_mode(crate::theme::UiThemeMode::Light);
        let summary = summarize_sheet_links(&app, Some(&rs_id), &tokens).expect("summary");
        assert!(summary.broken);
        assert_eq!(summary.accent, tokens.link_red);
        assert_eq!(summary.upstream_links.len(), 1);
        assert_eq!(summary.upstream_links[0].2, None, "missing upstream sheet must not be navigable");
    }

    #[test]
    fn cb_1927_reopen_rollup_only_reports_changed_external_links() {
        let dir = curvebook_testkit::TempDirGuard::new("cb1927_reopen").unwrap();
        let csv_path = dir.path().join("linked.csv");
        std::fs::write(&csv_path, "1\n2\n").unwrap();

        let mut app = UiApp::new();
        app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-1", "title": "Linked", "kind": "column", "cols": 1, "rows": 2 }))
            .unwrap();
        app.execute_command(
            "table.importCsv",
            serde_json::json!({ "sheet_id": "ds-1", "path": csv_path.display().to_string(), "link": true, "has_header": false }),
        )
        .unwrap();

        let unchanged = super::collect_project_reopen_rollup(&app);
        assert!(unchanged.linked_changes.is_empty(), "CB-1927: unchanged external link must not trigger reopen rollup: {unchanged:?}");

        std::fs::write(&csv_path, "10\n20\n").unwrap();
        let changed = super::collect_project_reopen_rollup(&app);
        assert_eq!(changed.linked_changes.len(), 1, "CB-1927: modified external file must trigger reopen rollup: {changed:?}");
        assert_eq!(changed.linked_changes[0].0, SheetId::new("ds-1"));
    }

    #[test]
    fn cb_1888_footer_zoom_out_from_fitted_scale_steps_from_effective_zoom() {
        let mut app = UiApp::new();
        app.execute_command(
            "sheet.createData",
            serde_json::json!({ "sheet_id": "ds-1", "title": "D", "kind": "xy", "rows": 2, "cols": 1, "auto_graph": true }),
        )
        .unwrap();
        let gid = app.document().graph_sheets[0].id.clone();
        app.nav.welcome.open = false;
        app.egui_views.launcher_open = false;
        app.execute_command("sheet.select", serde_json::json!({ "sheet_id": gid.as_str() })).unwrap();
        // Simulate a figure fitted to window at 45% (manual scale stays 1.0, last_effective_scale = 0.45).
        app.canvas_dialogs.canvas.zoom = 1.0;
        app.egui_views.canvas_view.last_effective_scale = 0.45;
        let mut views = app.egui_views.clone();
        let tokens = Tokens::for_mode(crate::theme::UiThemeMode::Light);
        let layout = tokens.metrics.solve_shell_layout(crate::egui_shell::ShellLayoutInput {
            viewport_w_pt: 1280.0,
            viewport_h_pt: 800.0,
            empty_workspace: false,
            navigator_open: false,
            inspector_open: false,
            family_open: false,
            leading_user_collapsed: false,
            trailing_user_collapsed: false,
            leading_width_override_pt: None,
            trailing_width_override_pt: None,
            host_draws_menu_bar: false,
            is_rtl: false,
        });
        let ctx_in = super::super::StatusFooterContext {
            tokens: &tokens,
            layout,
            history_can_back: false,
            history_can_forward: false,
            focused_sheet_id: Some(&gid),
            hover_readout: None,
            enabled: true,
        };
        let ctx = egui::Context::default();
        let viewport_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let raw = egui::RawInput { screen_rect: Some(viewport_rect), ..Default::default() };
        let mut meta = crate::egui_shell::FrameInspectMeta::default();
        let mut intents = crate::egui_shell::PendingUiIntents::default();
        let mut report = super::super::StatusFooterFrameReport::default();
        for _ in 0..2 {
            meta = crate::egui_shell::FrameInspectMeta::default();
            meta.viewport_rect = viewport_rect;
            let mut out = ctx.run_ui(raw.clone(), |ui| {
                report = super::super::render_status_footer(ui, &app, &mut views, ctx_in, &mut meta, &mut intents);
            });
            out.textures_delta.clear();
        }
        let zoom_out_pos = meta
            .find_by_widget_id("status.zoom.out")
            .unwrap_or_else(|| {
                let ids: Vec<_> = meta.entries.iter().map(|e| e.widget_id.as_str()).collect();
                panic!("missing status.zoom.out (h={}, zoom_vis={}); saw {ids:?}", layout.status_bar_h_pt, report.zoom_controls_visible)
            })
            .clipped_rect
            .center();
        let mut intents2 = crate::egui_shell::PendingUiIntents::default();
        for pressed in [true, false] {
            let mut input = raw.clone();
            input.events.push(egui::Event::PointerMoved(zoom_out_pos));
            input.events.push(egui::Event::PointerButton {
                pos: zoom_out_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let mut o = ctx.run_ui(input, |ui| {
                let _ = super::super::render_status_footer(
                    ui,
                    &app,
                    &mut views,
                    ctx_in,
                    &mut crate::egui_shell::FrameInspectMeta::default(),
                    &mut intents2,
                );
            });
            o.textures_delta.clear();
        }
        let ui_cmds: Vec<String> = intents2
            .intents()
            .iter()
            .filter_map(|i| match i {
                crate::egui_shell::UiIntent::UiCommand { command_id, .. } => Some(command_id.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(ui_cmds, vec![String::from("ui.zoom.out")], "CB-1888: footer '-' button must dispatch ui.zoom.out");
        let resp = crate::control_io::dispatch_ui_command(&mut app, "ui.zoom.out", &serde_json::json!({})).expect("ui.zoom.out");
        assert!(resp.is_some());
        assert!(
            app.canvas_dialogs.canvas.zoom < 0.45,
            "CB-1888: zooming out from 45% must decrease below 45%, got {}",
            app.canvas_dialogs.canvas.zoom
        );
    }

    #[test]
    fn changed_linked_file_is_not_read_for_the_reopen_rollup_before_it_is_authorized() {
        let dir = curvebook_testkit::TempDirGuard::new("rollup_unauthorized").unwrap();
        let csv_path = dir.path().join("linked.csv");
        std::fs::write(&csv_path, "1\n2\n").unwrap();
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-1", "title": "Linked", "kind": "column", "cols": 1, "rows": 2 }))
            .unwrap();
        app.execute_command(
            "table.importCsv",
            serde_json::json!({ "sheet_id": "ds-1", "path": csv_path.display().to_string(), "link": true, "has_header": false }),
        )
        .unwrap();
        std::fs::write(&csv_path, "10\n20\n").unwrap();

        // Reporting a change would prove the file was opened and hashed.
        app.session_mut().clear_authorized_external_link_paths();
        let unauthorized = super::collect_project_reopen_rollup(&app);
        assert!(unauthorized.linked_changes.is_empty(), "{unauthorized:?}");

        app.session_mut().authorize_external_link_path(&csv_path).unwrap();
        let authorized = super::collect_project_reopen_rollup(&app);
        assert_eq!(authorized.linked_changes.len(), 1, "{authorized:?}");
    }
}
