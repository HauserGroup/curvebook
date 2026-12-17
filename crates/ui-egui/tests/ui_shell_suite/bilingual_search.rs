//! Bilingual command-palette alias search, full analysis/equation coverage,
//! persistent row descriptions, and localized disabled reasons (`R36.6`).
#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::path::PathBuf;

use curvebook_render::RenderTargetSpec;
use curvebook_ui_egui::dialogs_canvas::ANALYSIS_CATALOG;
use curvebook_ui_egui::egui_shell::driver::build_driver_font_definitions;
use curvebook_ui_egui::egui_shell::inspect_bridge::{build_ui_tree_snapshot_from_egui, render_egui_shell_frame};
use curvebook_ui_egui::egui_shell::rasterizer::{EguiScreenshotRegions, EguiSoftwareRasterizer};
use curvebook_ui_egui::egui_shell::{EguiShellViewState, FrameInspectMeta, PendingUiIntents, Tokens};
use curvebook_ui_egui::inspect::{ScreenshotRegionTarget, ZLayer};
use curvebook_ui_egui::menus::{COMMAND_ALIASES, UI_COMMANDS};
use curvebook_ui_egui::search_engine::{
    SearchRecents, UnifiedSearchAction, UnifiedSearchKind, analysis_english_aliases, analysis_localized_synonyms, query_unified,
};
use curvebook_ui_egui::{UiApp, UiThemeMode, UiThemeSpec, ViewportMetrics, tr};
use egui::{Event, Pos2, RawInput, Rect, Vec2, ViewportId, ViewportInfo};
use serde_json::json;

use crate::common::TestRes;
use crate::helpers::exec;

fn make_palette_app(locale: &str, dark: bool, with_data: bool) -> Result<UiApp, String> {
    let mut app = UiApp::new();
    app.locale = locale.to_owned();
    app.theme = if dark { UiThemeSpec::for_mode(UiThemeMode::Dark) } else { UiThemeSpec::for_mode(UiThemeMode::Light) };
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    if with_data {
        exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "xy", "title": "Dose Response Assay", "auto_graph": true }))?;
        exec(&mut app, "sheet.select", json!({ "sheet_id": "ds-1" }))?;
    }
    app.sync_views();
    Ok(app)
}

struct PaletteShotHarness {
    ctx: egui::Context,
    rasterizer: EguiSoftwareRasterizer,
    app: UiApp,
    views: EguiShellViewState,
    meta: FrameInspectMeta,
    w_pt: f32,
    h_pt: f32,
    time_sec: f64,
    last_output: Option<egui::FullOutput>,
}

impl PaletteShotHarness {
    fn new(app: UiApp, w_pt: f32, h_pt: f32) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(build_driver_font_definitions());
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        tokens.apply_theme_to_ctx(&ctx);
        ctx.all_styles_mut(|style| {
            style.visuals.text_cursor.blink = false;
            style.scroll_animation = egui::style::ScrollAnimation::none();
            style.animation_time = 0.0;
        });
        let mut h = Self {
            ctx,
            rasterizer: EguiSoftwareRasterizer::new(),
            app,
            views: EguiShellViewState::default(),
            meta: FrameInspectMeta::new(),
            w_pt,
            h_pt,
            time_sec: 0.0,
            last_output: None,
        };
        h.step(Vec::new());
        h.step(Vec::new());
        h
    }

    fn step(&mut self, events: Vec<Event>) {
        if let Some(mut prev) = self.last_output.take() {
            self.rasterizer.consume_textures_set(&mut prev.textures_delta);
            self.rasterizer.consume_textures_free(&mut prev.textures_delta);
        }
        self.time_sec += 1.0 / 60.0;
        let raw_input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(self.w_pt, self.h_pt))),
            time: Some(self.time_sec),
            events,
            viewports: [(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })].into_iter().collect(),
            ..Default::default()
        };
        let mut intents = PendingUiIntents::default();
        let out = self.ctx.run_ui(raw_input, |ui| {
            let _ = render_egui_shell_frame(ui, &self.app, &mut self.views, &mut self.meta, &mut intents);
        });
        if !intents.is_empty() {
            let _ = intents.commit_all_if_settled(&mut self.app, false);
        }
        self.last_output = Some(out);
    }

    fn open_palette_with_query(&mut self, query: &str) {
        self.app.canvas_dialogs.open_command_palette();
        self.app.canvas_dialogs.command_palette.query = query.to_owned();
        self.app.canvas_dialogs.command_palette.selected_index = 0;
        self.step(Vec::new());
        self.step(Vec::new());
    }

    fn snapshot(&self) -> Result<curvebook_ui_egui::inspect::UiTreeSnapshot, String> {
        let out = self.last_output.as_ref().ok_or("no frame output")?;
        let metrics = ViewportMetrics::new(f64::from(self.w_pt), f64::from(self.h_pt), 1.0);
        Ok(build_ui_tree_snapshot_from_egui(&self.app, &self.meta, out.platform_output.accesskit_update.as_ref(), Some("dialog"), true, metrics))
    }

    fn painted_texts(&self) -> Vec<String> {
        fn walk(shapes: &[egui::Shape], out: &mut Vec<String>) {
            for shape in shapes {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => walk(v, out),
                    _ => {}
                }
            }
        }
        let mut texts = Vec::new();
        if let Some(out) = self.last_output.as_ref() {
            for clipped in &out.shapes {
                walk(std::slice::from_ref(&clipped.shape), &mut texts);
            }
        }
        texts
    }

    fn accesskit_description_for_widget(&self, widget_id: &str) -> Option<String> {
        let entry = self.meta.find_by_widget_id(widget_id)?;
        let out = self.last_output.as_ref()?;
        let update = out.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).and_then(|(_, node)| node.description().map(str::to_owned))
    }

    fn save_png_and_inspect(&mut self, png_path: &PathBuf, inspect_path: &PathBuf) -> Result<(), String> {
        let snap = self.snapshot()?;
        let inspect_json = serde_json::to_string_pretty(&snap).map_err(|e| format!("serialize inspect: {e}"))?;
        std::fs::write(inspect_path, inspect_json).map_err(|e| format!("write {}: {e}", inspect_path.display()))?;

        let mut out = self.last_output.take().ok_or("no frame output")?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let target = RenderTargetSpec { width_px: self.w_pt as u32, height_px: self.h_pt as u32, dpi: 96 };
        let tokens = Tokens::from_theme_spec(&self.app.theme, &self.app.locale);
        let (png, _, _) = self
            .rasterizer
            .render_egui_screenshot_png(
                &self.ctx,
                &mut out,
                target,
                ScreenshotRegionTarget::FullWindow,
                EguiScreenshotRegions::default(),
                tokens.surface_bg,
            )
            .map_err(|e| e.to_string())?;
        std::fs::write(png_path, png).map_err(|e| format!("write {}: {e}", png_path.display()))?;
        self.last_output = Some(out);
        Ok(())
    }
}

impl Drop for PaletteShotHarness {
    fn drop(&mut self) {
        if let Some(mut out) = self.last_output.take() {
            out.textures_delta.clear();
        }
    }
}

#[test]
fn canonical_english_queries_in_de_ja_fr_return_exact_command_analysis_and_equation_hits() -> TestRes {
    let recents = SearchRecents::new();
    let builtin_equations = curvebook_fit::list_builtin_equations();
    assert_eq!(ANALYSIS_CATALOG.len(), 43, "expected 43 entries in ANALYSIS_CATALOG");
    assert!(builtin_equations.len() >= 160, "expected full built-in equation library");

    for locale in ["de", "ja", "fr"] {
        let app = make_palette_app(locale, false, true)?;

        // 1. Canonical English command aliases return exact command hits in non-English locales.
        for (query, expected_cmd_id) in [
            (">curve fit", "fit.run"),
            (">IC50", "fit.run"),
            (">Welch", "stats.run"),
            (">ANOVA", "stats.run"),
            (">PDF", "ui.export.figure.open"),
            (">SVG", "ui.export.figure.open"),
            (">volcano", "ui.graph.create.open"),
            (">forest plot", "ui.graph.create.open"),
            (">heatmap", "ui.graph.create.open"),
            (">ROUT", "stats.run"),
            (">normalize", "transform.run"),
            (">baseline", "transform.run"),
        ] {
            let hits = query_unified(&app, query, 30, &recents);
            assert!(
                hits.iter().any(|h| matches!(&h.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == expected_cmd_id)),
                "[{locale}] expected command `{expected_cmd_id}` for `{query}`, got: {:?}",
                hits.iter().take(6).map(|h| (&h.title, &h.action)).collect::<Vec<_>>()
            );
        }

        // 2. Canonical English scientific queries return exact analysis hits.
        for (query, expected_analysis_id) in [
            ("=t-test", "stats.two_group"),
            ("=Mann-Whitney", "stats.two_group"),
            ("=Welch", "stats.two_group"),
            ("=ANOVA", "stats.one_way_anova"),
            ("=Kaplan-Meier", "stats.survival_km"),
            ("=survival", "stats.survival_km"),
            ("=Cox", "stats.survival_cox"),
            ("=PCA", "stats.pca"),
            ("=heatmap", "stats.corr_matrix"),
            ("=volcano", "stats.multiple_row_t_tests"),
            ("=forest plot", "stats.cmh"),
            ("=normalize", "transform.normalize"),
            ("=baseline", "transform.baseline"),
            ("=outlier", "stats.outliers"),
            ("=ROUT", "stats.outliers"),
        ] {
            let hits = query_unified(&app, query, 30, &recents);
            assert!(
                hits.iter().any(|h| matches!(h.action, UnifiedSearchAction::OpenAnalysis { catalog_id } if catalog_id == expected_analysis_id)),
                "[{locale}] expected analysis `{expected_analysis_id}` for `{query}`"
            );
        }

        // 3. Canonical English equation queries return exact built-in equation hits.
        for (query, expected_eq_id) in [
            ("=4PL", "log_agonist_vs_response_4pl"),
            ("=5PL", "log_agonist_vs_response_5pl"),
            ("=Michaelis-Menten", "michaelis_menten"),
            ("=Hill", "one_site_specific_hill"),
            ("=Boltzmann", "boltzmann_sigmoid"),
            ("=Gaussian", "gaussian"),
            ("=exponential", "one_phase_decay"),
        ] {
            let hits = query_unified(&app, query, 40, &recents);
            assert!(
                hits.iter().any(|h| matches!(&h.action, UnifiedSearchAction::OpenEquation { equation_id } if equation_id == expected_eq_id)),
                "[{locale}] expected equation `{expected_eq_id}` for `{query}`"
            );
        }

        // 4. Every single one of the 43 ANALYSIS_CATALOG entries is reachable via BOTH English
        //    aliases and localized `syn.<id>` queries.
        for entry in ANALYSIS_CATALOG {
            let en_probe = analysis_english_aliases(entry.id).first().copied().ok_or_else(|| format!("missing English alias for {}", entry.id))?;
            let en_hits = query_unified(&app, &format!("={en_probe}"), 256, &recents);
            assert!(
                en_hits.iter().any(|h| matches!(h.action, UnifiedSearchAction::OpenAnalysis { catalog_id } if catalog_id == entry.id)),
                "[{locale}] analysis `{}` unreachable via English alias `{en_probe}`",
                entry.id
            );

            let loc_probe = analysis_localized_synonyms(locale, entry.id)
                .first()
                .copied()
                .ok_or_else(|| format!("missing localized syn.{} for {locale}", entry.id))?;
            let loc_hits = query_unified(&app, &format!("={loc_probe}"), 256, &recents);
            assert!(
                loc_hits.iter().any(|h| matches!(h.action, UnifiedSearchAction::OpenAnalysis { catalog_id } if catalog_id == entry.id)),
                "[{locale}] analysis `{}` unreachable via localized synonym `{loc_probe}`",
                entry.id
            );
        }
    }

    // 5. All 43 analyses and all built-in equations are indexed under `=` in German locale, and
    //    every built-in equation is directly searchable by its ID/name.
    let de_app = make_palette_app("de", false, true)?;
    let all_ae = query_unified(&de_app, "=", 512, &recents);
    let analysis_count = all_ae.iter().filter(|i| i.kind == UnifiedSearchKind::Analysis).count();
    let eq_count = all_ae.iter().filter(|i| i.kind == UnifiedSearchKind::Equation).count();
    assert_eq!(analysis_count, ANALYSIS_CATALOG.len(), "every ANALYSIS_CATALOG entry must be indexed under `=`");
    assert_eq!(eq_count, builtin_equations.len(), "every built-in equation must be indexed under `=`");

    for eq in &builtin_equations {
        let hits = query_unified(&de_app, &format!("={}", eq.id), 32, &recents);
        assert!(
            hits.iter().any(|h| matches!(&h.action, UnifiedSearchAction::OpenEquation { equation_id } if equation_id == &eq.id)),
            "[de] built-in equation `{}` unreachable by id",
            eq.id
        );
    }

    Ok(())
}

#[test]
fn active_locale_synonyms_in_de_ja_fr_and_non_latin_locales_return_exact_hits() -> TestRes {
    let recents = SearchRecents::new();

    // German native scientific synonyms across commands, analyses, and equations.
    let de_app = make_palette_app("de", false, true)?;
    for (query, expected_analysis_id) in [
        ("Varianzanalyse", "stats.one_way_anova"),
        ("Kurvenanpassung", "fit.nonlinear"),
        ("Ausreißer", "stats.outliers"),
        ("Überlebensanalyse", "stats.survival_km"),
        ("Normalisierung", "transform.normalize"),
        ("Basislinie", "transform.baseline"),
        ("Hauptkomponentenanalyse", "stats.pca"),
    ] {
        let hits = query_unified(&de_app, query, 24, &recents);
        assert!(
            hits.iter().any(|h| matches!(h.action, UnifiedSearchAction::OpenAnalysis { catalog_id } if catalog_id == expected_analysis_id)),
            "[de] expected analysis `{expected_analysis_id}` for `{query}`"
        );
    }
    let de_vec = query_unified(&de_app, ">Vektorgrafik", 24, &recents);
    assert!(
        de_vec
            .iter()
            .any(|h| matches!(&h.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "ui.export.figure.open" || command_id == "export.svg")),
        "[de] expected figure/SVG export command for `>Vektorgrafik`"
    );
    for (query, expected_eq_id) in [("=Enzymkinetik", "michaelis_menten"), ("=exponentieller Zerfall", "one_phase_decay"), ("=Gauß", "gaussian")] {
        let hits = query_unified(&de_app, query, 30, &recents);
        assert!(
            hits.iter().any(|h| matches!(&h.action, UnifiedSearchAction::OpenEquation { equation_id } if equation_id == expected_eq_id)),
            "[de] expected equation `{expected_eq_id}` for `{query}`"
        );
    }

    // Japanese, French, Russian, Arabic, and Hebrew native synonyms.
    for (locale, query, expected_analysis_id) in [
        ("ja", "分散分析", "stats.one_way_anova"),
        ("ja", "カーブフィット", "fit.nonlinear"),
        ("ja", "生存解析", "stats.survival_km"),
        ("ja", "外れ値", "stats.outliers"),
        ("fr", "analyse de variance", "stats.one_way_anova"),
        ("fr", "ajustement de courbe", "fit.nonlinear"),
        ("fr", "courbe de survie", "stats.survival_km"),
        ("fr", "valeurs aberrantes", "stats.outliers"),
        ("ru", "дисперсионный анализ", "stats.one_way_anova"),
        ("ar", "تحليل التباين", "stats.one_way_anova"),
        ("he", "ניתוח שונות", "stats.one_way_anova"),
    ] {
        let app = make_palette_app(locale, false, true)?;
        let hits = query_unified(&app, query, 24, &recents);
        assert!(
            hits.iter().any(|h| matches!(h.action, UnifiedSearchAction::OpenAnalysis { catalog_id } if catalog_id == expected_analysis_id)),
            "[{locale}] expected analysis `{expected_analysis_id}` for native query `{query}`"
        );
    }

    Ok(())
}

#[test]
fn every_command_alias_target_id_validates_against_engine_and_ui_registries() {
    let engine_reg = curvebook_engine::cmd::registry();
    let ui_ids: HashSet<&str> = UI_COMMANDS.iter().map(|s| s.id).collect();
    let mut seen = HashSet::new();

    assert!(COMMAND_ALIASES.len() >= 80, "expected broad alias coverage across Engine & UI commands");
    for spec in COMMAND_ALIASES {
        assert!(seen.insert(spec.command_id), "duplicate command_id `{}` in COMMAND_ALIASES", spec.command_id);
        assert!(
            engine_reg.get(spec.command_id).is_some() || ui_ids.contains(spec.command_id),
            "unknown command_id `{}` in COMMAND_ALIASES",
            spec.command_id
        );
        assert!(!spec.aliases.is_empty(), "empty alias list for `{}`", spec.command_id);
    }
}

#[test]
fn ellipsized_palette_rows_keep_visible_subtitles_and_localized_disabled_reasons_in_ui_inspect() -> TestRes {
    // 1. Narrow viewport forces long equation title to ellipsize while keeping its subtitle visible
    //    in painted shapes, FrameInspectMeta, ui_inspect value, and AccessKit description (I4.3, §9.1).
    let mut narrow = PaletteShotHarness::new(make_palette_app("en", false, true)?, 440.0, 420.0);
    narrow.open_palette_with_query("log(agonist) vs. response, variable Hill slope");
    let snap = narrow.snapshot()?;
    assert_eq!(snap.active_dialog, "command_palette");
    let dialog_meta = narrow.meta.find_by_widget_id("palette.dialog").ok_or("missing palette.dialog in FrameInspectMeta")?;
    assert_eq!(dialog_meta.z_layer, ZLayer::ModalDialog);

    let ellipsized_meta = narrow
        .meta
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("palette.item.") && e.ellipsized)
        .ok_or("expected at least one ellipsized palette row at 440x420")?;
    assert!(ellipsized_meta.full_label.is_some(), "ellipsized row must record full_label");
    let ellipsized_wid = ellipsized_meta.widget_id.clone();
    let ellipsized_node = snap.find_widget(&ellipsized_wid).ok_or("ellipsized row missing in ui_inspect snapshot")?;
    let subtitle_val = ellipsized_node
        .value
        .as_ref()
        .and_then(serde_json::Value::as_str)
        .ok_or("ellipsized palette row must retain non-empty visible subtitle in ui_inspect value")?;
    assert!(!subtitle_val.trim().is_empty(), "subtitle must not be blank");
    assert!(subtitle_val.contains("Dose-Response"), "unexpected subtitle `{subtitle_val}`");

    let painted = narrow.painted_texts();
    assert!(
        painted.iter().any(|t| t.contains("Bottom, Top, LogEC50, HillSlope") || t.contains("Dose-Response (Stimulation) ·")),
        "expected human-readable painted subtitle text alongside ellipsized title; painted={painted:?}"
    );
    assert!(
        !subtitle_val.contains("log_agonist_vs_response_4pl") && !subtitle_val.contains('_'),
        "equation subtitle must not expose raw snake_case IDs: `{subtitle_val}`"
    );
    let ak_desc = narrow.accesskit_description_for_widget(&ellipsized_wid).ok_or("expected AccessKit description on ellipsized palette row")?;
    assert!(ak_desc.contains("Dose-Response"), "AccessKit description `{ak_desc}` must include visible subtitle");

    // 2. German locale with no Result sheet: English query finds the disabled command, and BOTH
    //    ui_inspect `disabled_reason`, footer copy, and AccessKit use localized German text.
    let mut de_disabled = PaletteShotHarness::new(make_palette_app("de", true, false)?, 1280.0, 800.0);
    de_disabled.open_palette_with_query("Change Analysis Parameters");
    let de_snap = de_disabled.snapshot()?;
    let item0 = de_snap.find_widget("palette.item.0").ok_or("missing palette.item.0 in de")?;
    let expected_de_reason = tr("de", "tooltip.disabled.need_result");
    let en_reason = tr("en", "tooltip.disabled.need_result");
    assert_ne!(expected_de_reason, en_reason, "German disabled reason must differ from English");
    assert!(!item0.enabled, "Change Analysis Parameters must be disabled without a Result sheet");
    assert_eq!(item0.disabled_reason.as_deref(), Some(expected_de_reason), "palette.item.0 must expose localized German disabled_reason");
    let de_ak_desc =
        de_disabled.accesskit_description_for_widget("palette.item.0").ok_or("expected AccessKit description on disabled German palette row")?;
    assert!(
        de_ak_desc.contains(expected_de_reason),
        "AccessKit description `{de_ak_desc}` must contain localized German reason `{expected_de_reason}`"
    );

    let de_painted = de_disabled.painted_texts();
    let expected_footer = format!("{}: {expected_de_reason}", tr("de", "palette.disabled_prefix"));
    assert!(
        de_painted.iter().any(|t| t.contains(&expected_footer)),
        "expected localized German disabled footer `{expected_footer}`; painted={de_painted:?}"
    );
    let expected_desc = item0.value.as_ref().and_then(serde_json::Value::as_str).ok_or("missing subtitle on palette.item.0")?;
    assert!(
        de_painted.iter().any(|t| t.contains(expected_desc) && t.contains(&expected_footer)),
        "expected footer to show BOTH description `{expected_desc}` and `{expected_footer}`; painted={de_painted:?}"
    );

    // 3. German locale with no DataSheet: disabled `=4PL` equation row uses localized German reason.
    de_disabled.open_palette_with_query("=4PL");
    let de_eq_snap = de_disabled.snapshot()?;
    let eq_row = de_eq_snap.find_widget("palette.item.0").ok_or("missing palette.item.0 for =4PL")?;
    assert!(!eq_row.enabled);
    assert_eq!(eq_row.disabled_reason.as_deref(), Some(tr("de", "nav.disabled_need_data")));

    // 4. §9.1 accessibility sanity across visible palette widgets: non-empty labels, valid bounds.
    let de_dlg = de_eq_snap.dialog.as_ref().ok_or("missing dialog snapshot")?;
    for w in de_dlg.tabs.iter().chain(&de_dlg.controls).chain(&de_dlg.buttons) {
        assert!(!w.label.trim().is_empty(), "empty label on {}", w.widget_id);
        let bounds = w.bounds.ok_or_else(|| format!("missing bounds on {}", w.widget_id))?;
        assert!(bounds[2] > 0.0 && bounds[3] > 0.0, "degenerate bounds on {}: {:?}", w.widget_id, bounds);
    }

    Ok(())
}

fn assert_rendered_palette_qa_case(label: &str, locale: &str, dark: bool, with_data: bool, w: f32, h: f32, query: &str) -> TestRes {
    let mut harn = PaletteShotHarness::new(make_palette_app(locale, dark, with_data)?, w, h);
    harn.open_palette_with_query(query);

    // Zero half-sliced bottom row: every recorded visible palette row must be unclipped vertically.
    let visible_rows: Vec<_> = harn.meta.entries.iter().filter(|e| e.widget_id.starts_with("palette.item.")).collect();
    assert!(!visible_rows.is_empty(), "{label}: expected visible palette rows");
    for row in &visible_rows {
        let unclipped_h = row.unclipped_rect.height();
        let clipped_h = row.clipped_rect.height();
        assert!(
            clipped_h >= unclipped_h - 1.0,
            "{label}: row `{}` (`{}`) vertically sliced: clipped_h={clipped_h:.1} < unclipped_h={unclipped_h:.1}",
            row.widget_id,
            row.label
        );
    }

    // Zero ellipsized painted category badges.
    let painted = harn.painted_texts();
    for bad_pill in ["Multivar…", "Groupe…", "XY & Re…", "Dose-Re…", "Column …"] {
        assert!(!painted.iter().any(|t| t == bad_pill), "{label}: found truncated badge `{bad_pill}` in painted={painted:?}");
    }

    if locale == "de" {
        for expected_tab in [
            tr("de", "palette.scope.all"),
            tr("de", "palette.scope.sheets"),
            tr("de", "palette.scope.analyses"),
            tr("de", "palette.scope.commands"),
            tr("de", "palette.scope.columns"),
        ] {
            assert!(painted.iter().any(|t| t == expected_tab), "{label}: missing German tab `{expected_tab}` in {painted:?}");
        }
        for en_leak in ["@ Sheets", "= Analyses & Eq", "> Commands", "# Columns", "Welcome ▾", "Welcome Hub"] {
            assert!(!painted.iter().any(|t| t == en_leak), "{label}: untranslated English `{en_leak}` leaked into German UI");
        }
        for txt in &painted {
            assert!(!txt.starts_with("Analyze/") && !txt.starts_with("Change/"), "{label}: untranslated English menu prefix `{txt}`");
        }
    }

    if label == "de_disabled_dark" {
        assert!(
            painted.iter().any(|t| t.contains(tr("de", "status.welcome"))),
            "expected localized German Welcome chip in status bar; painted={painted:?}"
        );
        assert!(
            painted.iter().any(|t| t == tr("de", "status.welcome_hub")),
            "expected localized German Welcome Hub in status bar; painted={painted:?}"
        );
        let param_rows: Vec<_> = visible_rows.iter().filter(|r| r.label.contains("Analyseparameter bearbeiten")).collect();
        assert_eq!(param_rows.len(), 1, "expected single deduplicated Analyseparameter bearbeiten row, got: {param_rows:?}");
    }

    if label == "en_long_desktop" {
        assert!(
            painted.iter().any(|t| t.contains("continuous and categorical predictors.")),
            "expected complete Multiple Regression description in footer; painted={painted:?}"
        );
        assert!(!painted.iter().any(|t| t.contains("— Mult")), "footer must not chop mid-word: {painted:?}");
    }

    Ok(())
}

#[test]
fn qa_palette_invariants_zero_truncation_localization_dedup_equations_and_snapped_rows() -> TestRes {
    use curvebook_ui_egui::egui_shell::command_palette::filter_palette_commands;

    let recents = SearchRecents::new();

    // 1. Every palette-visible command has a localized `cmd_desc.*` entry in catalog.tsv and zero
    //    duplicate normalized titles in English or German.
    for locale in ["en", "de"] {
        let app = make_palette_app(locale, false, true)?;
        let cmds = filter_palette_commands(&app, "", 512);
        assert!(!cmds.is_empty());
        let mut seen_titles = HashSet::new();
        for cmd in &cmds {
            let norm = cmd.label.trim().trim_end_matches('\u{2026}').trim_end_matches("...").trim().to_lowercase();
            assert!(seen_titles.insert(norm.clone()), "[{locale}] duplicate palette command title `{}` (cmd `{}`)", cmd.label, cmd.id);
            assert!(
                curvebook_ui_egui::i18n::try_tr(locale, &format!("cmd_desc.{}", cmd.id)).is_some(),
                "[{locale}] palette-visible command `{}` missing `cmd_desc.{}` in catalog.tsv",
                cmd.id,
                cmd.id
            );
        }
    }

    // 2. Zero raw snake_case equation IDs in ANY built-in equation subtitle (en & de), and zero
    //    truncated category badges across all 5 domains.
    for locale in ["en", "de"] {
        let app = make_palette_app(locale, false, true)?;
        let all_ae = query_unified(&app, "=", 512, &recents);
        for item in &all_ae {
            assert!(
                !item.category_badge.contains("...") && !item.category_badge.contains('\u{2026}'),
                "[{locale}] truncated category badge: `{}`",
                item.category_badge
            );
            if item.kind == UnifiedSearchKind::Equation {
                assert!(!item.subtitle.contains('_'), "[{locale}] equation `{}` subtitle contains raw snake_case: `{}`", item.title, item.subtitle);
            }
        }
        let eq_4pl = query_unified(&app, "=4PL", 16, &recents);
        let first_eq = eq_4pl.iter().find(|i| i.kind == UnifiedSearchKind::Equation).ok_or("missing 4PL equation hit")?;
        assert!(
            first_eq.subtitle.contains("Bottom") && first_eq.subtitle.contains("HillSlope"),
            "[{locale}] expected human-readable parameter summary in 4PL subtitle, got `{}`",
            first_eq.subtitle
        );
    }

    // 3. Rendered Command Palette invariants across desktop & narrow viewports, en/de, light/dark.
    for (label, locale, dark, with_data, w, h, query) in [
        ("en_long_desktop", "en", false, true, 1280.0, 800.0, "Multiple Regression"),
        ("de_4pl_light", "de", false, true, 1280.0, 800.0, "4PL"),
        ("de_anova_dark", "de", true, true, 1280.0, 800.0, "ANOVA"),
        ("de_disabled_dark", "de", true, false, 1280.0, 800.0, "Change Analysis Parameters"),
        ("en_narrow_compact", "en", false, true, 440.0, 420.0, "log(agonist) vs. response, variable Hill slope"),
    ] {
        assert_rendered_palette_qa_case(label, locale, dark, with_data, w, h, query)?;
    }

    Ok(())
}

#[test]
fn capture_optional_palette_screenshots() -> TestRes {
    let Ok(dir) = std::env::var("CB_CAPTURE_PALETTE_SHOTS_DIR") else {
        return Ok(());
    };
    let prefix = std::env::var("CB_SHOT_PREFIX").unwrap_or_else(|_| String::from("shot"));
    let out_dir = PathBuf::from(dir);
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("create_dir_all: {e}"))?;

    let cases: &[(&str, &str, bool, bool, f32, f32, &str)] = &[
        ("light_en_long_row", "en", false, true, 1280.0, 800.0, "Multiple Regression"),
        ("compact_en_ellipsized", "en", false, true, 640.0, 420.0, "log(agonist) vs. response, variable Hill slope"),
        ("narrow_en_ellipsized", "en", false, true, 440.0, 420.0, "log(agonist) vs. response, variable Hill slope"),
        ("light_de_4pl", "de", false, true, 1280.0, 800.0, "4PL"),
        ("dark_de_anova", "de", true, true, 1280.0, 800.0, "ANOVA"),
        ("light_de_welch", "de", false, true, 1280.0, 800.0, "Welch"),
        ("light_de_varianzanalyse", "de", false, true, 1280.0, 800.0, "Varianzanalyse"),
        ("dark_de_disabled", "de", true, false, 1280.0, 800.0, "Change Analysis Parameters"),
        ("light_de_disabled", "de", false, false, 1280.0, 800.0, "Change Analysis Parameters"),
    ];

    for &(slug, locale, dark, with_data, w, h, query) in cases {
        let mut harness = PaletteShotHarness::new(make_palette_app(locale, dark, with_data)?, w, h);
        harness.open_palette_with_query(query);
        harness.save_png_and_inspect(&out_dir.join(format!("{prefix}_{slug}.png")), &out_dir.join(format!("{prefix}_{slug}_inspect.json")))?;
    }
    Ok(())
}

#[test]
fn cb_1312_recent_action_respects_engine_command_ui_enabled() -> TestRes {
    use curvebook_ui_egui::search_engine::UnifiedSearchItem;

    let mut app = make_palette_app("en", false, true)?;
    let ds_id = app.document().data_sheets.first().map(|d| d.id.as_str().to_owned()).ok_or("missing data sheet")?;
    app.execute_command("sheet.freeze", json!({ "sheet_id": ds_id })).map_err(|e| e.to_string())?;

    let mut recents = SearchRecents::default();
    recents.record(&UnifiedSearchItem {
        kind: UnifiedSearchKind::Command,
        title: String::from("Paste"),
        subtitle: String::new(),
        category_badge: String::from("Command"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 100,
        action: UnifiedSearchAction::RunCommand { command_id: String::from("table.paste"), is_ui_command: false },
        completion_text: String::from("Paste"),
    });
    recents.record(&UnifiedSearchItem {
        kind: UnifiedSearchKind::Command,
        title: String::from("Freeze Sheet"),
        subtitle: String::new(),
        category_badge: String::from("Command"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 100,
        action: UnifiedSearchAction::RunCommand { command_id: String::from("sheet.freeze"), is_ui_command: false },
        completion_text: String::from("Freeze Sheet"),
    });

    let results = query_unified(&app, "", 20, &recents);
    for cmd_id in ["table.paste", "sheet.freeze"] {
        let hit = results
            .iter()
            .find(|item| matches!(&item.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == cmd_id))
            .ok_or_else(|| format!("missing recent `{cmd_id}` in empty query results"))?;
        assert!(!hit.enabled, "CB-1312: recent `{cmd_id}` must be disabled on a frozen DataSheet");
    }
    Ok(())
}
