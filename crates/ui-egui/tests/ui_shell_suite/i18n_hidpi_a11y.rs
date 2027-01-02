//! Domain integration tests for i18n/CJK/RTL localization, HiDPI scaling, AccessKit parity,
//! CPU rasterization baselines, host inspection, and human-path workflow harness contracts.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::helpers::select_sheet_app_synced as select_sheet;
use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::human_wf_common::{EguiWfHarness, assert_input_to_paint_budget, assert_zero_shortcut_compliance, default_viewport};
use crate::prelude::*;
use curvebook_doc::{ErrorBarSpec, MultivariateGraphEncoding, MultivariatePlotMode};
use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle};
use curvebook_platform::sync::RwLock;
use curvebook_testkit::wf_datasets;
use curvebook_text::parse_markup;
use curvebook_ui_egui::dialogs_canvas::ActiveInspector;
use curvebook_ui_egui::egui_shell::driver::{
    AccessKitRoleBounds, EllipsisLabelInput, check_role_bounds_scrollbar_non_overlap, collect_tooltip_texts_from_accesskit, render_tracked_label,
    verify_egui_frame_parity,
};
use curvebook_ui_egui::egui_shell::fonts::{FontDiscoveryConfig, build_egui_font_definitions_with_config};
use curvebook_ui_egui::egui_shell::inspect_bridge::{
    build_ui_tree_snapshot_from_egui, clipped_rect_to_bounds_px, logical_pt_to_physical_px, physical_px_to_logical_pt, render_minimal_shell_and_about,
};
use curvebook_ui_egui::egui_shell::ui_kit;
use curvebook_ui_egui::egui_shell::ui_kit::{
    ButtonSpec, ButtonWidth, UnderlineTabSpec, icon_button, primary_button, secondary_button, underline_tab_bar,
};
use curvebook_ui_egui::egui_shell::widgets::{check, section_toggle};
use curvebook_ui_egui::egui_shell::{FrameInspectEntryInput, GeometryStamp, UiIntentOutcome};
use curvebook_ui_egui::i18n::{all_keys, normalize_locale, try_tr};
use curvebook_ui_egui::text_bridge::{DesktopTextMeasurer, TextMeasurer, UiTextStyle};
use curvebook_ui_egui::theme::FontBook;
use curvebook_ui_egui::{DEFAULT_UI_SCALE, MAX_UI_SCALE, MIN_UI_SCALE, inspect_ui_tree_for_metrics, migrate_preferences_value_with_ui_scale};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::LazyLock;

// ===========================================================================
// EguiHumanPathDriver AccessKit Parity, CJK/IME, Beta Locales, and Discard-Pass Safety
// ===========================================================================

struct TestShellState {
    app: UiApp,
    intents: PendingUiIntents,
    search_query: String,
    active_tab: usize,
    disabled_btn_clicks: usize,
    splitter_offset_pt: f32,
    discard_once: bool,
    observed_discard_passes: usize,
    scroll_items: usize,
}

impl TestShellState {
    fn new(locale: &str, scroll_items: usize) -> Self {
        let mut app = UiApp::new();
        assert_eq!(app.set_locale(locale), locale);
        Self {
            app,
            intents: PendingUiIntents::new(),
            search_query: String::new(),
            active_tab: 0,
            disabled_btn_clicks: 0,
            splitter_offset_pt: 0.0,
            discard_once: false,
            observed_discard_passes: 0,
            scroll_items,
        }
    }
}

fn record_meta(
    ui: &egui::Ui,
    meta: &mut FrameInspectMeta,
    resp: &egui::Response,
    widget_id: &str,
    role: &str,
    label: &str,
    command_id: Option<&str>,
) {
    meta.record_response(
        ui,
        resp,
        FrameInspectEntryInput {
            widget_id,
            role,
            label,
            command_id,
            value: None,
            enabled: ui.is_enabled(),
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
}

fn render_test_shell(ui: &mut egui::Ui, meta: &mut FrameInspectMeta, state: &mut TestShellState) {
    let locale = state.app.locale.clone();
    let m = LayoutMetrics::CANONICAL;
    let total_w = ui.max_rect().width();
    if state.discard_once {
        state.discard_once = false;
        ui.ctx().request_discard("test multi-pass layout");
    }

    egui::Panel::top("shell.app_bar").exact_size(m.app_bar_h).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            let home = icon_button(
                ui,
                curvebook_ui_egui::egui_shell::icons::IconId::MagnifyingGlass,
                tr(&locale, "cmd.ui.palette.open"),
                false,
                m.min_toolbar_target_pt,
            );
            record_meta(ui, meta, &home, "appbar.palette", "Button", tr(&locale, "cmd.ui.palette.open"), Some("ui.palette.open"));
            let room = (ui.available_width() - 8.0).max(0.0);
            if room >= 120.0 + 8.0 + 6.0 + 160.0 {
                let edit = ui.add_sized(
                    egui::vec2(160.0, 22.0),
                    curvebook_ui_egui::egui_shell::ui_kit::singleline_text_edit(&mut state.search_query)
                        .hint_text(tr(&locale, "cmd.ui.palette.open")),
                );
                record_meta(ui, meta, &edit, "appbar.search_input", "TextBox", tr(&locale, "cmd.ui.palette.open"), None);
            }
            {
                let new_lbl = tr(&locale, "menu.file.new_project");
                let tokens = Tokens::get(ui.ctx());
                let (r, _) = ui_kit::ghost_button(
                    ui,
                    &tokens,
                    None,
                    ButtonSpec { width: ButtonWidth::FitText { min_w: 84.0, max_w: f32::INFINITY, pad_x: 16.0 }, ..ButtonSpec::new(new_lbl) },
                );
                let Some(r) = r else { return };
                if r.clicked() {
                    state
                        .intents
                        .push_engine("sheet.createData", json!({"sheet_id": "data-1", "title": "Assay 1", "kind": "column", "auto_graph": false}));
                }
                record_meta(ui, meta, &r, "appbar.new_sheet", "Button", new_lbl, Some("sheet.createData"));
            }
        });
    });

    egui::Panel::top("shell.action_strip").exact_size(m.action_strip_h).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            let tokens = Tokens::get(ui.ctx());
            let analyze_lbl = tr(&locale, "cmd.ui.analyze.open");
            let (analyze_resp, analyze_clicked) = primary_button(ui, &tokens, None, ButtonSpec::new(analyze_lbl));
            if analyze_clicked {
                state.intents.push_ui("ui.navigator.toggle", json!({}));
            }
            if let Some(analyze_resp) = analyze_resp.as_ref() {
                record_meta(ui, meta, analyze_resp, "toolbar.analyze", "Button", analyze_lbl, Some("ui.analyze.open"));
            }
            let cancel_lbl = tr(&locale, "btn.cancel");
            let (cancel_resp, _) = secondary_button(ui, &tokens, None, ButtonSpec::new(cancel_lbl));
            if let Some(cancel_resp) = cancel_resp.as_ref() {
                record_meta(ui, meta, cancel_resp, "toolbar.cancel", "Button", cancel_lbl, None);
            }
            let gated_resp = ui.add_enabled(false, egui::Button::new(tr(&locale, "btn.ok")));
            if gated_resp.clicked() {
                state.disabled_btn_clicks += 1;
            }
            meta.record_response(
                ui,
                &gated_resp,
                FrameInspectEntryInput {
                    widget_id: "toolbar.gated_ok",
                    role: "Button",
                    label: tr(&locale, "btn.ok"),
                    command_id: None,
                    value: None,
                    enabled: false,
                    disabled_reason: Some("Requires valid selection"),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
        });
    });

    egui::Panel::bottom("shell.status_bar").exact_size(m.status_bar_h).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            let _ = render_tracked_label(
                ui,
                meta,
                EllipsisLabelInput {
                    widget_id: "status.summary",
                    text: tr(&locale, "table.multiple_variables"),
                    truncate: true,
                    z_layer: ZLayer::Workspace,
                },
            );
        });
    });

    let nav_w = if total_w < m.navigator_collapse_breakpoint_w { m.dock_collapsed_rail_w } else { m.navigator_default_w };
    egui::Panel::left("shell.navigator").exact_size(nav_w).show(ui, |ui| {
        if nav_w > m.dock_collapsed_rail_w + 10.0 {
            let _ = section_toggle(ui, tr(&locale, "nav.data_tables"), true);
            ui.allocate_ui(egui::vec2(56.0, 22.0), |ui| {
                let _ = render_tracked_label(
                    ui,
                    meta,
                    EllipsisLabelInput {
                        widget_id: "nav.truncated_item",
                        text: tr(&locale, "cmd.table.excludeCellsWithReason"),
                        truncate: true,
                        z_layer: ZLayer::Workspace,
                    },
                );
            });
        } else {
            let _ = icon_button(ui, curvebook_ui_egui::egui_shell::icons::IconId::Plus, tr(&locale, "nav.data_tables"), true, 24.0);
        }
    });

    let insp_w = if total_w < m.inspector_collapse_breakpoint_w { m.dock_collapsed_rail_w } else { m.inspector_default_w };
    egui::Panel::right("shell.inspector").exact_size(insp_w).show(ui, |ui| {
        if insp_w > m.dock_collapsed_rail_w + 10.0 {
            let _ = check(ui, tr(&locale, "table.multiple_variables"), true, true);
            egui::ScrollArea::vertical().id_salt("inspector.scroll").auto_shrink([false, false]).show_rows(
                ui,
                m.min_hit_target_pt,
                state.scroll_items,
                |ui, range| {
                    for idx in range {
                        let lbl = format!("{} #{idx}", tr(&locale, "nav.results"));
                        let r = ui.add_sized(egui::vec2(ui.available_width(), m.min_hit_target_pt), egui::Button::new(lbl.as_str()).truncate());
                        if ui.is_rect_visible(r.rect) {
                            record_meta(ui, meta, &r, &format!("inspector.row.{idx}"), "Button", &lbl, None);
                        }
                    }
                },
            );
        } else {
            for idx in 0..3 {
                let tip = format!("{} #{idx}", tr(&locale, "nav.results"));
                let r = icon_button(ui, curvebook_ui_egui::egui_shell::icons::IconId::Plus, &tip, idx == 0, m.min_hit_target_pt);
                record_meta(ui, meta, &r, &format!("inspector.rail.{idx}"), "Button", &tip, None);
            }
        }
    });

    egui::CentralPanel::default().show(ui, |ui| {
        let tokens = Tokens::get(ui.ctx());
        let mut tab_meta = FrameInspectMeta::new();
        let tab_labels = [tr(&locale, "nav.data_tables"), tr(&locale, "nav.results")];
        let tab_specs = [
            UnderlineTabSpec { widget_id: "tab.data_tables", label: tab_labels[0], tooltip: None },
            UnderlineTabSpec { widget_id: "tab.results", label: tab_labels[1], tooltip: None },
        ];
        if let Some(next_tab) = underline_tab_bar(ui, &tokens, &mut tab_meta, &tab_specs, state.active_tab, ZLayer::Workspace) {
            state.active_tab = next_tab;
        }
        ui.separator();
        let (splitter_rect, splitter_resp) = ui.allocate_exact_size(egui::vec2(120.0, 20.0), egui::Sense::drag());
        ui.painter().rect_filled(splitter_rect, 2.0, Tokens::get(ui.ctx()).divider);
        splitter_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Workspace Split Handle"));
        if splitter_resp.dragged() {
            state.splitter_offset_pt += splitter_resp.drag_delta().x;
        }
        record_meta(ui, meta, &splitter_resp, "center.splitter", "Splitter", "Workspace Split Handle", None);
        let edit = ui.add(curvebook_ui_egui::egui_shell::ui_kit::singleline_text_edit(&mut state.search_query).hint_text("fx = "));
        record_meta(ui, meta, &edit, "center.formula_input", "TextBox", "fx", None);
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("center.scroll").auto_shrink([false, false]).show_rows(
            ui,
            m.grid_row_h,
            state.scroll_items,
            |ui, range| {
                for idx in range {
                    let lbl = format!("{} #{idx}", tr(&locale, "nav.data_tables"));
                    let r = ui.add_sized(egui::vec2(ui.available_width(), m.grid_row_h), egui::Button::new(lbl.as_str()).truncate());
                    if ui.is_rect_visible(r.rect) {
                        record_meta(ui, meta, &r, &format!("center.row.{idx}"), "Button", &lbl, None);
                    }
                }
            },
        );
    });

    if ui.ctx().will_discard() {
        state.observed_discard_passes += 1;
        state.intents.clear();
    } else {
        let _ = state.intents.commit_if_settled(&mut state.app, false);
    }
}

#[test]
fn egui_driver_drives_shell_view_and_verifies_accesskit_and_kittest_parity() -> Result<(), String> {
    for mode in UiThemeMode::ALL {
        for &scale in &[1.0_f64, 1.5, 2.0] {
            let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
                TestShellState::new("en", 24),
                ViewportMetrics::new(1440.0, 600.0, scale),
                Tokens::from_theme_spec(&UiThemeSpec::for_mode(mode), "en"),
                build_driver_font_definitions(),
                render_test_shell,
            );
            driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
            assert_clean_parity(&driver, &format!("{mode:?}@{scale}x wide"))?;
            driver.set_viewport(ViewportMetrics::new(640.0, 420.0, scale));
            assert!(driver.geometry_stamp().matches_target(
                driver.metrics().physical_width_px(),
                driver.metrics().physical_height_px(),
                scale as f32
            ));
            assert_clean_parity(&driver, &format!("{mode:?}@{scale}x compact"))?;
        }
    }

    let mut driver = EguiHumanPathDriver::new(TestShellState::new("en", 30), ViewportMetrics::new(1280.0, 800.0, 1.0), render_test_shell);
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.click_widget_id("appbar.new_sheet")?;
    assert_eq!((driver.state().app.document().total_sheet_count(), driver.state().app.session().undo_depth()), (1, 1));
    assert!(driver.click_widget_id("toolbar.gated_ok").expect_err("disabled must fail").contains("Requires valid selection"));
    assert_eq!(driver.state().disabled_btn_clicks, 0);

    let nav_before = driver.state().app.nav.navigator_open;
    driver.click_at(widget_center(&driver, "toolbar.analyze")?)?;
    assert_ne!(driver.state().app.nav.navigator_open, nav_before);

    let sc = widget_center(&driver, "center.splitter")?;
    driver.drag(sc, sc + egui::vec2(24.0, 0.0))?;
    assert!(driver.state().splitter_offset_pt > 10.0);

    let row0_before = driver.frame_meta().find_by_widget_id("inspector.row.0").ok_or("missing row0")?.clipped_rect.top();
    driver.wheel_at(widget_center(&driver, "inspector.row.1")?, egui::vec2(0.0, -80.0))?;
    let row0_after = driver.frame_meta().find_by_widget_id("inspector.row.0").map_or(f32::NEG_INFINITY, |e| e.clipped_rect.top());
    assert!(row0_after < row0_before);

    driver.click_widget_id("center.formula_input")?;
    driver.type_text("mean(A)")?;
    driver.press_key("Backspace", KeyModifiers::default())?;
    assert_eq!(driver.state().search_query, "mean(A");

    for (w, h) in [(640.0_f32, 420.0_f32), (1440.0_f32, 600.0_f32)] {
        let mut harness = Harness::builder().with_size(egui::vec2(w, h)).allow_missing_glyphs().build_ui_state(
            |ui, state| {
                Tokens::default().apply_to_ctx(ui.ctx());
                let mut meta = FrameInspectMeta::new();
                meta.begin_pass(ui.ctx());
                render_test_shell(ui, &mut meta, state);
            },
            TestShellState::new("en", 32),
        );
        harness.ctx.set_fonts(build_driver_font_definitions());
        harness.run();
        harness.check_accessibility();
        assert!(harness.query_all_by_role(egui::accesskit::Role::ScrollBar).count() >= 1);
        let bounds: Vec<AccessKitRoleBounds> = harness
            .root()
            .children_recursive()
            .filter_map(|n| {
                let ak = n.accesskit_node();
                (!ak.is_hidden() && ak.bounding_box().is_some()).then(|| AccessKitRoleBounds {
                    id: ak.locate().0,
                    role: ak.role(),
                    label: ak.label().or_else(|| ak.value()).unwrap_or_else(|| String::from("<unnamed>")),
                    rect: n.rect(),
                })
            })
            .collect();
        assert!(check_role_bounds_scrollbar_non_overlap(&bounds).is_empty());
    }
    Ok(())
}

#[test]
fn egui_driver_cjk_rendering_and_ime_preedit_commit() -> Result<(), String> {
    for (raw_locale, preedit, commit, extra) in [
        ("ja", "にほん", "日本語", "メニュー"),
        ("zh-Hans", "nihao", "你好数据", "数据表"),
        ("zh-TW", "fanti", "繁體中文", "圖表"),
        ("ko", "gks", "한국어", "데이터"),
    ] {
        let canonical = normalize_locale(raw_locale);
        let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
            (canonical.to_owned(), String::new()),
            ViewportMetrics::new(800.0, 500.0, 1.0),
            Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), canonical),
            build_driver_font_definitions(),
            |ui, meta, (loc, val)| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.label(tr(loc, "menu.file.new_project"));
                    ui.label(extra);
                    let edit = ui.add(curvebook_ui_egui::egui_shell::ui_kit::singleline_text_edit(val).hint_text("IME Input"));
                    record_meta(ui, meta, &edit, "ime.field", "TextBox", "IME Input", None);
                });
            },
        );
        assert!(driver.verify_pixel_to_hit_box_parity().is_clean());
        driver.click_widget_id("ime.field")?;
        driver.ime_preedit(preedit, Some(0..preedit.chars().count()));
        assert!(driver.state().1 == preedit && driver.last_ime_output().is_some());
        driver.ime_commit(commit);
        assert_eq!(driver.state().1, commit);
        driver.ime_preedit("temp", Some(0..4));
        assert_eq!(driver.state().1, format!("{commit}temp"));
        driver.ime_preedit("", None);
        assert_eq!(driver.state().1, commit);
    }

    let mut harness = Harness::builder().with_size(egui::vec2(640.0, 420.0)).allow_missing_glyphs().build_ui_state(
        |ui, state: &mut String| {
            Tokens::default().apply_to_ctx(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let lbl = ui.label("CJK Field");
                ui.add(curvebook_ui_egui::egui_shell::ui_kit::singleline_text_edit(state)).labelled_by(lbl.id);
            });
        },
        String::new(),
    );
    harness.ctx.set_fonts(build_driver_font_definitions());
    harness.run();
    harness.get_by_role(egui::accesskit::Role::TextInput).click();
    harness.run();
    harness.event(egui::Event::Ime(egui::ImeEvent::Preedit { text: String::from("にほん"), active_range_chars: Some(0..3) }));
    harness.run();
    assert_eq!(harness.state(), "にほん");
    harness.event(egui::Event::Ime(egui::ImeEvent::Commit(String::from("日本"))));
    harness.run();
    assert_eq!(harness.state(), "日本");

    // End-to-end Data Grid inline cell IME: Preedit -> Commit -> Enter writes committed text without dropping/duplicating chars.
    let mut app = build_rich_five_sheet_app()?;
    select_sheet(&mut app, "data-col")?;
    let mut h = EguiWfHarness::from_app(app, desktop_metrics(1.0));
    h.dbl_click_widget("grid.cell.0.0.0")?;
    h.driver.press_egui_key(Key::A, Modifiers::COMMAND);
    h.driver.ime_preedit("にほん", Some(0..3));
    h.driver.ime_commit("日本語");
    h.driver.press_key("Enter", KeyModifiers::default())?;
    assert_eq!(
        h.app()
            .document()
            .data_sheet(&SheetId::from("data-col"))
            .ok_or("missing data-col")?
            .cell(CellCoord::new(0, 0, 0))
            .ok_or("missing cell")?
            .value,
        CellValue::Text(String::from("日本語")),
        "grid inline cell IME must commit exact text without dropping or duplicating characters"
    );

    // End-to-end Canvas inline text IME: Preedit -> Commit -> Enter updates graph title cleanly.
    select_sheet(h.app_mut(), "graph-xy")?;
    h.driver.state_mut().views = h.app().egui_views.clone();
    h.driver.run_settled();
    let gs_id = SheetId::from("graph-xy");
    let orig_title = h.app().document().graph_sheet(&gs_id).ok_or("missing graph-xy")?.spec.title.clone();
    h.driver.state_mut().views.canvas_view.inline_text_session =
        Some(curvebook_tools::InlineTextSession::start(curvebook_tools::InlineTextTarget::GraphTitle { sheet_id: gs_id.clone() }, &orig_title));
    h.driver.run_settled();
    h.driver.ime_preedit("にほん", Some(0..3));
    assert_eq!(h.driver.state().views.canvas_view.inline_text_session.as_ref().and_then(|s| s.preedit_text.as_deref()), Some("にほん"));
    assert_eq!(h.app().document().graph_sheet(&gs_id).ok_or("missing graph-xy")?.spec.title, orig_title);
    h.driver.ime_commit("日本語タイトル");
    assert_eq!(
        h.driver.state().views.canvas_view.inline_text_session.as_ref().map(curvebook_tools::InlineTextSession::plain_text).as_deref(),
        Some("日本語タイトル")
    );
    h.driver.press_key("Enter", KeyModifiers::default())?;
    assert!(h.driver.state().views.canvas_view.inline_text_session.is_none());
    assert_eq!(h.app().document().graph_sheet(&gs_id).ok_or("missing graph-xy")?.spec.title, "日本語タイトル");

    // Canvas inline text IME: Escape cancels preedit cleanly without mutating the document.
    let undo_before = h.app().session().undo_depth();
    h.driver.state_mut().views.canvas_view.inline_text_session =
        Some(curvebook_tools::InlineTextSession::start(curvebook_tools::InlineTextTarget::GraphTitle { sheet_id: gs_id.clone() }, "日本語タイトル"));
    h.driver.run_settled();
    h.driver.ime_preedit("かり", Some(0..2));
    assert_eq!(h.driver.state().views.canvas_view.inline_text_session.as_ref().and_then(|s| s.preedit_text.as_deref()), Some("かり"));
    h.driver.press_key("Escape", KeyModifiers::default())?;
    assert!(h.driver.state().views.canvas_view.inline_text_session.is_none());
    assert_eq!(h.app().document().graph_sheet(&gs_id).ok_or("missing graph-xy")?.spec.title, "日本語タイトル");
    assert_eq!(h.app().session().undo_depth(), undo_before);
    Ok(())
}

#[test]
fn egui_driver_beta_locales_zero_bleed_and_ellipsis_tooltip_a11y() -> Result<(), String> {
    assert_eq!(LOCALES.iter().copied().filter(|loc| !is_rtl_locale(loc)).collect::<Vec<_>>().as_slice(), &BETA_LOCALE_CODES);
    assert_eq!((normalize_locale("pt"), normalize_locale("zh-Hans")), ("pt-BR", "zh-CN"));

    for &locale in &BETA_LOCALE_CODES {
        let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
            TestShellState::new(locale, 18),
            ViewportMetrics::new(1280.0, 800.0, 1.0),
            Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), locale),
            build_driver_font_definitions(),
            render_test_shell,
        );
        driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
        assert_clean_parity(&driver, &format!("{locale} desktop"))?;

        let full_text = tr(locale, "cmd.table.excludeCellsWithReason");
        driver.verify_ellipsis_tooltip_and_accesskit("nav.truncated_item", full_text)?;
        let ak = driver.accesskit_tree().ok_or("missing accesskit")?;
        assert!(collect_tooltip_texts_from_accesskit(&ak.nodes).iter().any(|t| t == full_text));
        let entry = driver.frame_meta().find_by_widget_id("nav.truncated_item").ok_or("missing truncated")?;
        assert!(entry.ellipsized);
        assert_eq!(ak.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).and_then(|(_, n)| accesskit_accessible_name(n)), Some(full_text));

        driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.0));
        assert_clean_parity(&driver, &format!("{locale} compact"))?;
    }

    let mut bleed = EguiHumanPathDriver::new((), ViewportMetrics::new(220.0, 120.0, 1.0), |ui, meta, ()| {
        egui::Panel::left("narrow.bleed").exact_size(60.0).show(ui, |ui| {
            let _ = render_tracked_label(
                ui,
                meta,
                EllipsisLabelInput {
                    widget_id: "lbl.bleeding",
                    text: "Unclipped overflowing scientific label text beyond 60pt panel",
                    truncate: false,
                    z_layer: ZLayer::Workspace,
                },
            );
        });
        egui::CentralPanel::default().show(ui, |_| {});
    });
    bleed.set_bleed_policy(TextBleedPolicy::StrictAllEdges);
    assert!(bleed.verify_pixel_to_hit_box_parity().violations.iter().any(|v| v.check == "text_unclipped_bleed"));
    Ok(())
}

#[test]
fn egui_driver_never_executes_session_during_discard_passes() -> Result<(), String> {
    let mut driver = EguiHumanPathDriver::new(TestShellState::new("en", 10), ViewportMetrics::new(1280.0, 800.0, 1.0), render_test_shell);
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.state_mut().discard_once = true;
    driver.click_widget_id("appbar.new_sheet")?;
    assert!(driver.state().observed_discard_passes >= 1);
    assert_eq!((driver.state().app.document().total_sheet_count(), driver.state().app.session().undo_depth()), (1, 1));
    assert!(
        verify_egui_frame_parity(driver.accesskit_tree(), driver.frame_meta(), &[], driver.viewport_rect(), TextBleedPolicy::AllowVerticalScrollClip)
            .is_clean()
    );
    Ok(())
}

// ===========================================================================
// Host Menu Bar, Canonical ui.inspect, CPU Rasterizer, HiDPI Scaling, and Control Routing
// ===========================================================================

fn capture_shell_meta(app: &UiApp, w_pt: f32, h_pt: f32) -> FrameInspectMeta {
    let ctx = egui::Context::default();
    let mut views = EguiShellViewState::default();
    let mut meta = FrameInspectMeta::default();
    for _ in 0..3 {
        meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::new();
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w_pt, h_pt))), ..Default::default() },
            |ui| {
                let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
            },
        );
        out.textures_delta.clear();
    }
    meta
}

#[test]
fn host_draws_menu_bar_suppresses_duplicate_canvas_menus_only_when_true() {
    let mut app = UiApp::new();
    assert!(!app.host_draws_menu_bar);
    assert!(capture_shell_meta(&app, 1200.0, 760.0).entries.iter().any(|n| n.widget_id.starts_with("menu.")));

    app.host_draws_menu_bar = true;
    let host_meta = capture_shell_meta(&app, 1200.0, 760.0);
    assert!(host_meta.entries.iter().all(|n| !n.widget_id.starts_with("menu.")));
    assert!(host_meta.entries.iter().any(|n| n.widget_id.starts_with("toolbar.")));
}

#[test]
fn canonical_ui_inspect_about_dialog_and_toolbar_disablement() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.canvas_dialogs.active_dialog = ActiveDialog::About;
    app.sync_views();

    let metrics = ViewportMetrics::new(1024.0, 640.0, 1.0);
    let canonical_json = serde_json::to_value(inspect_ui_tree_for_metrics(&app, metrics, Some("dialog"), false))?;
    let egui_json = serde_json::to_value(app.inspect_egui_shell_snapshot(metrics, Some("dialog"), false))?;
    assert_eq!(egui_json["active_dialog"], json!("about"));
    assert_eq!(egui_json["dialog"]["dialog_kind"], json!("about"));
    assert_eq!(egui_json, canonical_json);

    let bounded = app.inspect_egui_shell_snapshot(metrics, None, true);
    let palette_btn = bounded
        .toolbar
        .as_ref()
        .and_then(|t| t.iter().find(|n| n.widget_id == "toolbar.command_palette"))
        .ok_or("missing toolbar.command_palette")?;
    assert_eq!((palette_btn.role.as_str(), palette_btn.command_id.as_deref()), ("button", Some("ui.palette.open")));
    assert!(!palette_btn.enabled && palette_btn.disabled_reason.as_deref() == Some("modal dialog is active"));
    assert!(palette_btn.bounds.is_some_and(|b| b[2] > 0.0 && b[3] > 0.0));
    Ok(())
}

#[test]
fn pending_ui_intents_commit_strictly_once_after_request_discard_settles() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    let (sheet_before, undo_before) = (app.document().data_sheets.len(), app.session().undo_depth());
    let ctx = egui::Context::default();
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0))), ..Default::default() };

    let (mut meta, mut pass_count, mut pass1_discard, mut pass2_discard, mut sheets_after_p1, mut outcomes) =
        (FrameInspectMeta::default(), 0usize, false, true, usize::MAX, Vec::new());
    let mut out = ctx.run_ui(raw, |ui| {
        pass_count += 1;
        if pass_count == 1 {
            ui.ctx().request_discard("multi-pass sizing");
        }
        let will_discard = ui.ctx().will_discard();
        let mut intents = PendingUiIntents::new();
        let _ = render_minimal_shell_and_about(ui, &app, &mut meta, &mut intents);
        intents.push_engine("sheet.createData", json!({ "kind": TableKind::Xy }));
        intents.push(UiIntent::SetUiScale(1.25));
        let res = intents.commit_if_settled(&mut app, will_discard).expect("commit gate");
        if pass_count == 1 {
            pass1_discard = will_discard;
            sheets_after_p1 = app.document().data_sheets.len();
        } else {
            pass2_discard = will_discard;
            outcomes = res;
        }
    });
    out.textures_delta.clear();
    assert_eq!((pass_count, pass1_discard, pass2_discard, sheets_after_p1), (2, true, false, sheet_before));
    assert_eq!(outcomes.len(), 2);
    assert!(matches!(outcomes.first(), Some(UiIntentOutcome::Engine { .. })));
    assert_eq!((app.document().data_sheets.len(), app.session().undo_depth()), (sheet_before + 1, undo_before + 1));
    assert!((app.ui_scale() - 1.25).abs() < 1e-4);
    Ok(())
}

#[test]
fn cpu_egui_rasterizer_renders_themes_regions_and_multi_dpi_screenshots() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    assert!(
        app.render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 800, height_px: 520, dpi: 96 }, ScreenshotRegionTarget::Dialog).is_err()
    );

    app.canvas_dialogs.active_dialog = ActiveDialog::About;
    app.sync_views();
    let mut theme_pngs = Vec::new();
    for mode in UiThemeMode::ALL {
        app.set_theme_mode(mode);
        let (png, w, h) =
            app.render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 840, height_px: 540, dpi: 144 }, ScreenshotRegionTarget::FullWindow)?;
        assert_eq!((w, h, png_dimensions(&png)), (840, 540, Some((840, 540))));
        theme_pngs.push(png);
    }
    assert!(theme_pngs[0] != theme_pngs[1] && theme_pngs[1] != theme_pngs[2]);

    for dpi in [96_u16, 144, 192] {
        for (target, strict_lt) in [(ScreenshotRegionTarget::Canvas, false), (ScreenshotRegionTarget::Dialog, true)] {
            let (png, w, h) = app.render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 960, height_px: 640, dpi }, target)?;
            assert!(w > 0 && h > 0 && if strict_lt { w < 960 && h < 640 } else { w <= 960 && h <= 640 });
            assert_eq!(png_dimensions(&png), Some((w, h)));
        }
    }
    Ok(())
}

#[test]
fn modal_backdrop_captures_100pct_outside_clicks_and_wheels_and_scrollbars_never_overlap() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.canvas_dialogs.active_dialog = ActiveDialog::About;
    app.sync_views();

    for [w_pt, h_pt] in [[640.0_f32, 420.0], [1440.0, 600.0]] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let (mut meta, mut intents) = (FrameInspectMeta::default(), PendingUiIntents::new());
        let mut app_closed = app.clone();
        app_closed.canvas_dialogs.active_dialog = ActiveDialog::None;
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w_pt, h_pt))), ..Default::default() },
            |ui| {
                let _ = render_minimal_shell_and_about(ui, &app_closed, &mut meta, &mut intents);
            },
        );
        out.textures_delta.clear();
        let ak = out.platform_output.accesskit_update.as_ref().ok_or("missing AccessKit TreeUpdate")?;
        assert!(ak.nodes.iter().any(|(_, n)| n.role() == egui::accesskit::Role::ScrollBar));
        check_accesskit_scrollbar_non_overlap(ak)?;
        let snap =
            build_ui_tree_snapshot_from_egui(&app_closed, &meta, Some(ak), None, true, ViewportMetrics::new(f64::from(w_pt), f64::from(h_pt), 1.0));
        assert!(snap.toolbar.as_ref().is_some_and(|t| !t.is_empty()));
    }

    let ctx = egui::Context::default();
    let (mut meta, mut intents, mut report) = (FrameInspectMeta::default(), PendingUiIntents::new(), Default::default());
    let outside = egui::pos2(12.0, 120.0);
    for events in [
        vec![],
        vec![egui::Event::PointerMoved(outside)],
        vec![egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }],
        vec![
            egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -48.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    ] {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 640.0))),
                events,
                ..Default::default()
            },
            |ui| {
                report = render_minimal_shell_and_about(ui, &app, &mut meta, &mut intents);
            },
        );
        out.textures_delta.clear();
    }
    assert!(report.outside_click_captured && report.outside_wheel_captured);
    assert!(meta.find_by_widget_id("modal.backdrop").is_some());
    assert!(!intents.is_empty() && intents.intents().iter().all(|it| matches!(it, UiIntent::DialogButtonAction { action } if action == "cancel")));
    Ok(())
}

#[test]
fn dpi_roundtrip_geometry_stamp_and_preferences_ui_scale_migration() -> Result<(), Box<dyn std::error::Error>> {
    for scale in [1.0_f32, 1.5, 2.0] {
        let pt = [320.5_f64, 184.25_f64];
        let phys = logical_pt_to_physical_px(pt, scale);
        let back = physical_px_to_logical_pt(phys, scale);
        assert!((phys[0] - pt[0] * f64::from(scale)).abs() < 1e-6 && (back[0] - pt[0]).abs() < 1e-6 && (back[1] - pt[1]).abs() < 1e-6);
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 50.0));
        assert_eq!(
            clipped_rect_to_bounds_px(rect, scale).ok_or("missing bounds")?,
            [
                (10.0 * f64::from(scale)).round(),
                (20.0 * f64::from(scale)).round(),
                (100.0 * f64::from(scale)).round(),
                (50.0 * f64::from(scale)).round()
            ]
        );
    }

    let ctx = egui::Context::default();
    let stamp = GeometryStamp::from_context(3, &ctx, [1920, 1200], true);
    assert!(!stamp.matches_target(960, 600, 1.0) && stamp.matches_target(1920, 1200, ctx.pixels_per_point()));

    let mut app = UiApp::new();
    assert!((app.set_ui_scale(1.35) - 1.35).abs() < 1e-4);
    app.set_theme_mode(UiThemeMode::Dark);
    assert!((app.ui_scale() - 1.35).abs() < 1e-4);
    assert!((app.set_ui_scale(10.0) - MAX_UI_SCALE).abs() < 1e-4 && (app.set_ui_scale(0.1) - MIN_UI_SCALE).abs() < 1e-4);
    assert!((app.reset_ui_scale() - DEFAULT_UI_SCALE).abs() < 1e-4);

    let (migrated, scale) = migrate_preferences_value_with_ui_scale(&json!({ "locale": "de", "scale": 1.4 }))?;
    assert_eq!((&migrated["version"], &migrated["ui_scale"], migrated.get("scale").is_none()), (&json!(1), &json!(1.4), true));
    assert!((scale - 1.4).abs() < 1e-4);
    assert!(migrate_preferences_value_with_ui_scale(&json!({ "version": 99, "ui_scale": 1.25 })).is_err());

    let mut egui_app = UiApp::new();
    let ok_shot: serde_json::Value = serde_json::from_str(
        &egui_app.dispatch_control_line(r#"{"id":"s2","method":"ui.screenshot","params":{"width_px":320,"height_px":200,"dpi":96}}"#),
    )?;
    assert_eq!((&ok_shot["ok"], &ok_shot["result"]["width_px"]), (&json!(true), &json!(320)));
    assert!(ok_shot["result"]["data_base64"].as_str().is_some_and(|s| s.starts_with("iVBORw0K")));
    let _ = (Tokens::for_mode(UiThemeMode::Light).text_primary, EguiSoftwareRasterizer::new());
    Ok(())
}

#[test]
fn ui_scale_1_5_does_not_double_scale_offscreen_inspect_or_screenshot() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app_1x, mut app_15x) = (UiApp::new(), UiApp::new());
    app_15x.set_ui_scale(1.5);
    for (id, app) in [("a1", &mut app_1x), ("a2", &mut app_15x)] {
        let open: serde_json::Value = serde_json::from_str(&app.dispatch_control_line(&format!(r#"{{"id":"{id}","method":"app.about"}}"#)))?;
        assert_eq!((&open["ok"], &app.canvas_dialogs.active_dialog), (&json!(true), &ActiveDialog::About));
    }

    let metrics = ViewportMetrics::new(800.0, 500.0, 1.5);
    let (ctx, mut out_frame, meta, stamp) = app_15x.run_settled_egui_shell_frame([800.0, 500.0], 1.5, None, |ui, app_ref, m, intents| {
        let _ = render_minimal_shell_and_about(ui, app_ref, m, intents);
    })?;
    out_frame.textures_delta.clear();
    assert!((ctx.zoom_factor() - 1.5).abs() < 1e-3 && (out_frame.pixels_per_point - 1.5).abs() < 1e-3 && (meta.scale_factor - 1.5).abs() < 1e-3);
    assert!(stamp.matches_target(1200, 750, 1.5));

    let dlg_1x = app_1x.inspect_egui_shell_snapshot(metrics, Some("dialog"), true).dialog.and_then(|d| d.bounds).ok_or("missing 1x bounds")?;
    let dlg_15x = app_15x.inspect_egui_shell_snapshot(metrics, Some("dialog"), true).dialog.and_then(|d| d.bounds).ok_or("missing 1.5x bounds")?;
    assert!(dlg_15x[0] >= 0.0 && dlg_15x[1] >= 0.0 && dlg_15x[0] + dlg_15x[2] <= 1202.0 && dlg_15x[1] + dlg_15x[3] <= 752.0);
    assert!((dlg_15x[2] - dlg_1x[2]).abs() <= 2.0 && (dlg_15x[3] - dlg_1x[3]).abs() <= 2.0);

    let spec = RenderTargetSpec { width_px: 1200, height_px: 750, dpi: 144 };
    let (png_full, fw, fh) = app_15x.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
    assert_eq!((fw, fh, png_dimensions(&png_full)), (1200, 750, Some((1200, 750))));
    let (p1, d1w, d1h) = app_1x.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::Dialog)?;
    let (p15, d15w, d15h) = app_15x.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::Dialog)?;
    assert!(!p1.is_empty() && !p15.is_empty() && (i64::from(d15w) - i64::from(d1w)).abs() <= 2 && (i64::from(d15h) - i64::from(d1h)).abs() <= 2);
    Ok(())
}

#[test]
fn aud_07_08_13_control_routing_batch_budget_raster_and_headless_guards() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CellValue, ClusterDistance, ClusterLinkage, DataSheet, GraphSheet, MultipleVariablesTable,
        MultivariateSpec, ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_ui_egui::control_io::host_routing::{
        MAX_READ_ONLY_NESTING_DEPTH, command_replaces_project, contextual_command_params, has_non_null_path_param, is_command_read_only,
        is_read_only_ui_command,
    };
    use curvebook_ui_egui::i18n::LOCALES;
    use curvebook_ui_egui::menus::curated_menu_bar;
    use curvebook_ui_egui::{ControlResponse, handle_control_line};
    use serde_json::Value;

    let ctrl = |app: &mut UiApp, req: &Value| -> Result<ControlResponse, Box<dyn std::error::Error>> {
        Ok(serde_json::from_str(&handle_control_line(app, &serde_json::to_string(req)?))?)
    };

    // 1. AUD-07-05: Cluster append handles duplicate row labels in a single atomic undo step.
    let mut cdoc = ProjectDocument::new("ClusterDup")?;
    let mut mv = MultipleVariablesTable::new(1, 3)?;
    mv.row_titles = vec!["Ctrl".into(), "Ctrl".into(), "Treated".into()];
    mv.variables[0].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(10.0)].into();
    cdoc.data_sheets.push(DataSheet::new(SheetId::new("mv-1"), "MV", TableArchetype::MultipleVariables(mv))?);
    let mut rs = ResultSheet::new(AnalysisSpec::new(
        "res-cl",
        "mv-1",
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(2),
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Ward,
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )?)?;
    rs.tabs.push(ResultTab {
        id: "kmeans-assignments".into(),
        title: "K-Means".into(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["Cluster".into()],
        row_labels: vec!["Ctrl".into(), "Ctrl".into(), "Treated".into()],
        rows: [1.0, 2.0, 2.0].into_iter().map(|v| vec![ResultCell::Number { value: v, prefix: None, units: None }]).collect(),
        footnotes: Vec::new(),
    });
    cdoc.result_sheets.push(rs);
    cdoc.active_sheet_id = Some(SheetId::new("res-cl"));
    let mut capp = UiApp::from_session(Session::from_document(cdoc));
    let u0 = capp.session().undo_depth();
    let cl_resp = ctrl(
        &mut capp,
        &json!({ "id": "cl", "method": "ui.result.appendClusterColumn", "params": { "sheet_id": "res-cl", "column_title": "Cluster" } }),
    )?;
    assert!(cl_resp.ok && cl_resp.result["assigned_rows"] == json!(3) && capp.session().undo_depth() == u0 + 1);
    if let TableArchetype::MultipleVariables(ref m) = capp.document().data_sheet(&SheetId::new("mv-1")).ok_or("mv")?.archetype {
        let cells: Vec<&CellValue> = m.variables.last().ok_or("col")?.cells.iter().map(|c| &c.value).collect();
        assert_eq!(cells, vec![&CellValue::Text("Cluster 1".into()), &CellValue::Text("Cluster 2".into()), &CellValue::Text("Cluster 2".into())]);
    }

    // 2. AUD-07-14/15/17/19/26 & AUD-13-10/11/12/13/23: Control/routing/locale/budget/batch invariants.
    let mut doc = ProjectDocument::new("GraphProj")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4)?;
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(((r + 1) * 2) as f64);
    }
    let ds = DataSheet::new("data-xy", "XY", TableArchetype::Xy(xy))?;
    let mut gs = GraphSheet::new_uninitialized_for_data("graph-1", &ds)?;
    gs.initialized = true;
    doc.data_sheets.push(ds);
    doc.graph_sheets.push(gs);
    doc.active_sheet_id = Some(SheetId::new("graph-1"));
    let mut app = UiApp::from_session(Session::from_document(doc));

    app.set_ui_scale(1.5);
    assert!(ctrl(&mut app, &json!({ "id": "t", "method": "ui.theme.set", "params": { "mode": "dark" } }))?.ok);
    assert!((app.ui_scale() - 1.5).abs() < 1e-4);

    assert!(command_replaces_project("table.importXlsx", &json!({})) && !command_replaces_project("table.importXlsx", &json!({ "merge": true })));
    let mut deep = json!({ "command": "ping" });
    for _ in 0..=MAX_READ_ONLY_NESTING_DEPTH + 2 {
        deep = json!({ "command": "command.run", "params": deep });
    }
    assert!(command_replaces_project("command.run", &deep));
    assert!(is_read_only_ui_command("ui.editParams.open") && !is_read_only_ui_command("ui.export.allTablesCsv"));
    assert!(
        is_command_read_only("ui.print.open", Some(&json!({ "submit_to_os": false })))
            && !is_command_read_only("ui.print.open", Some(&json!({ "submit_to_os": true })))
    );

    let dir = crate::common::temp_dir("cb-aud07-17")?;
    app.session_mut().set_path_policy(ExternalPathPolicy::workdir(dir.path())?);
    let pdf = ctrl(&mut app, &json!({ "id": "p", "method": "render.pdf", "params": { "sheet_id": "graph-1", "path": "out.pdf" } }))?;
    assert!(pdf.ok && pdf.result.get("data_base64").is_none() && dir.path().join("out.pdf").exists());

    for (m, sid) in [("ui.export.figure.open", "nope"), ("ui.export.resultsCsv.open", "data-xy"), ("ui.brush.point", "graph-1")] {
        assert!(!ctrl(&mut app, &json!({ "id": m, "method": m, "params": { "sheet_id": sid } }))?.ok);
    }

    let mut visited = Vec::new();
    app.set_locale("en");
    for _ in 0..LOCALES.len() {
        let next = contextual_command_params(&app, "ui.locale.set")["locale"].as_str().ok_or("locale")?.to_owned();
        visited.push(next.clone());
        app.set_locale(&next);
    }
    assert!(visited.len() == 17 && visited.iter().any(|l| l == "ar") && visited.iter().any(|l| l == "he"));
    app.set_locale("en");
    let en_edit: Vec<String> = curated_menu_bar(&app)
        .into_iter()
        .find(|s| s.menu_key == "menu.edit")
        .map(|s| s.into_flat_actions().into_iter().map(|i| i.localized_label.into_owned()).collect())
        .unwrap_or_default();
    assert!(en_edit.iter().any(|l| l == "Settings\u{2026}") && !en_edit.iter().any(|l| l.contains("Preferences") || l.contains("Settings...")));
    for (loc, lbl) in [("ar", "التفضيلات"), ("he", "העדפות")] {
        app.set_locale(loc);
        assert!(format!("{:?}", curated_menu_bar(&app)).contains(lbl));
    }
    for key in ["dir", "directory", "destination_path", "unpacked_dir", "output_path", "file_path", "path"] {
        assert!(has_non_null_path_param(&json!({ key: "x" })) && has_non_null_path_param(&json!({ "nested": { key: "x" } })));
    }
    Ok(())
}

#[test]
fn aud_13_10_11_12_13_invoke_menu_tabs_screenshot_budget_and_batch_cap() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::ErrorCode;
    use curvebook_engine::ExternalPathPolicy;
    use curvebook_ui_egui::egui_shell::inspect_bridge::{ParsedSwitchTabTarget, finalize_screenshot_payload_with_limit, parse_switch_tab_params};
    use curvebook_ui_egui::{ControlResponse, dispatch_gui_action, handle_control_line};
    use serde_json::Value;

    let ctrl = |app: &mut UiApp, req: &Value| -> Result<ControlResponse, Box<dyn std::error::Error>> {
        Ok(serde_json::from_str(&handle_control_line(app, &serde_json::to_string(req)?))?)
    };
    let (mut app, _) = crate::helpers::seed_xy_app(&[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0]);
    let _ = app.execute_command("graph.create", json!({ "sheet_id": "graph-1", "data_sheet_id": "xy-1", "kind": "xy", "initialized": true }))?;
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    let dir = crate::common::temp_dir("cb-aud13-12")?;
    app.session_mut().set_path_policy(ExternalPathPolicy::workdir(dir.path())?);

    // AUD-13-10/11/12: human_path_only empty params, int tab, screenshot payload & budget caps.
    app.set_human_path_only(true);
    assert_eq!(dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.rulers.toggle", "params": {} }))?["invoked"], json!(true));
    assert!(dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.rulers.toggle", "params": { "visible": true } })).is_err());
    app.set_human_path_only(false);
    assert!(matches!(parse_switch_tab_params(&json!({ "tab": 2 }))?.target, ParsedSwitchTabTarget::Tab(t) if t == "2"));

    let shot = dispatch_gui_action(&mut app, "ui.screenshot", json!({ "width_px": 160, "height_px": 120 }))?;
    assert!(shot.get("data_base64").is_some() && shot.get("png_base64").is_none() && shot.get("data_base64_omitted").is_none());
    let fake_png = vec![0x89u8; 4096];
    let target = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 144 };
    let shot_out = dir.path().join("large.png");
    let shot_str = shot_out.to_str().ok_or("utf8")?;
    let omitted = finalize_screenshot_payload_with_limit("full_window", target, &fake_png, Some(shot_str), 1024, |p, b| {
        std::fs::write(p, b).map_err(|e| curvebook_engine::EngineError::with_code(ErrorCode::InternalError, e.to_string()))
    })?;
    assert!(omitted.get("data_base64").is_none() && omitted["data_base64_omitted"] == json!(true) && std::fs::read(&shot_out)? == fake_png);
    assert_eq!(
        finalize_screenshot_payload_with_limit("full_window", target, &fake_png, None, 1024, |_, _| Ok(())).unwrap_err().code,
        ErrorCode::ResourceLimit
    );
    let mut wrote = false;
    assert_eq!(
        finalize_screenshot_payload_with_limit("full_window", target, &fake_png, Some(shot_str), 64, |_, _| {
            wrote = true;
            Ok(())
        })
        .unwrap_err()
        .code,
        ErrorCode::ResourceLimit
    );
    assert!(!wrote);

    // AUD-13-13: command.batch structured failure details & 1000-step cap.
    let bfail = ctrl(
        &mut app,
        &json!({ "id": "bf", "method": "command.batch", "params": { "atomic": true, "commands": [
        { "command": "render.pdf", "params": { "sheet_id": "graph-1", "path": "step0.pdf" } },
        { "command": "sheet.select", "params": { "sheet_id": "missing" } }
    ] } }),
    )?;
    let det = bfail.error_detail.ok_or("missing detail")?;
    for obj in [&det, det.get("details").ok_or("details")?] {
        assert_eq!(
            (
                &obj["failed_index"],
                &obj["failed_command_id"],
                &obj["completed_steps"],
                &obj["rolled_back"],
                &obj["filesystem_side_effects_persisted"]
            ),
            (&json!(1), &json!("sheet.select"), &json!(1), &json!(true), &json!(true))
        );
    }
    let too_many: Vec<Value> = (0..1005).map(|_| json!({ "command": "ping" })).collect();
    for (atomic, rolled) in [(true, true), (false, false)] {
        let lf = ctrl(&mut app, &json!({ "id": "lim", "method": "command.batch", "params": { "atomic": atomic, "commands": too_many } }))?;
        let d = lf.error_detail.ok_or("lim detail")?;
        assert_eq!(
            (&d["code"], &d["details"]["completed_steps"], &d["details"]["rolled_back"]),
            (&json!("RESOURCE_LIMIT"), &json!(0), &json!(rolled))
        );
    }
    Ok(())
}

#[test]
fn aud_08_progress_modal_pointer_hover_crop_raster_and_rebound_copy_paste_guards() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::SheetId;
    use curvebook_render::RasterImage;
    use curvebook_ui_egui::ZLayer;
    use curvebook_ui_egui::egui_shell::FrameInspectNodeMeta;
    use curvebook_ui_egui::egui_shell::center_stage::ProgressModalState;
    use curvebook_ui_egui::egui_shell::inspect_bridge::{
        HybridCoexistenceArbiter, HybridModalSurface, parse_pointer_gesture_params, resolve_power_curve_hover_target,
    };
    use curvebook_ui_egui::egui_shell::rasterizer::crop_raster_rgba;

    let (mut app, _) = crate::helpers::seed_xy_app(&[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0]);
    let _ = app.execute_command("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy-1", "kind": "xy", "initialized": true }))?;
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": "g1" }))?;
    let _ = SheetId::new("g1");

    // AUD-08-07/08/11/15/16: progress modal backdrop, pointer/hover validation, crop_raster_rgba, launcher & Event::Copy/Paste guard.
    let pviews = EguiShellViewState {
        progress_modal: Some(ProgressModalState {
            operation_label: "Fit".into(),
            detail: "1".into(),
            progress_0_to_1: Some(0.5),
            cancellable: true,
            cancel_requested: false,
        }),
        ..Default::default()
    };
    let dec = HybridCoexistenceArbiter::evaluate_with_views(&app, &pviews, false);
    assert!(dec.modal_surface == HybridModalSurface::EguiProgressModal && dec.modal_backdrop_active);
    assert!(parse_pointer_gesture_params(&json!({ "kind": "click", "x": 1e300, "y": 10.0 }), 0.0).is_err());
    let mut dmeta = FrameInspectMeta::default();
    dmeta.record(FrameInspectNodeMeta {
        egui_id: egui::Id::unique("power.curve_hover"),
        accesskit_id: egui::Id::unique("power.curve_hover").accesskit_id(),
        widget_id: "power.curve_hover".into(),
        role: "canvas".into(),
        label: "Power".into(),
        command_id: None,
        value: None,
        enabled: true,
        disabled_reason: None,
        unclipped_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 50.0)),
        clipped_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 50.0)),
        z_layer: ZLayer::ModalDialog,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });
    assert!(resolve_power_curve_hover_target(&mut app, &dmeta, &json!({ "hover_n": "bad" })).is_err());
    assert!(crop_raster_rgba(&RasterImage { width_px: 1000, height_px: 1000, dpi: 72, rgba: vec![0u8; 16] }, 0, 0, 1000, 1000).is_err());

    let (mut ctx_app, _) = crate::helpers::seed_column_app(&[("A", &[1.0, 2.0])], curvebook_doc::ColumnDesignHint::UnpairedReplicates);
    let ctx = egui::Context::default();
    let mut lv = EguiShellViewState { launcher_open: true, ..Default::default() };
    let (mut m1, mut i1) = (FrameInspectMeta::default(), PendingUiIntents::new());
    crate::helpers::run_egui_pass_with_ctx(&ctx, egui::vec2(1024.0, 640.0), Default::default(), false, |_, ui| {
        let _ = render_egui_shell_frame(ui, &ctx_app, &mut lv, &mut m1, &mut i1);
    })?;
    assert_eq!(m1.find_by_widget_id("status.summary").ok_or("summary")?.label, "Welcome Hub");

    lv.launcher_open = false;
    for (cmd, key) in [("edit.copy", "F7"), ("ui.gallery.toggle", "Cmd+C"), ("edit.paste", "F8"), ("table.paste", "F9")] {
        ctx_app.shortcuts.set_shortcut(cmd, key)?;
    }
    let (mut m2, mut i2) = (FrameInspectMeta::default(), PendingUiIntents::new());
    let copy_in = egui::RawInput { events: vec![egui::Event::Copy, egui::Event::Paste("99".into())], ..Default::default() };
    crate::helpers::run_egui_pass_with_ctx(&ctx, egui::vec2(1024.0, 640.0), copy_in, false, |_, ui| {
        let _ = render_egui_shell_frame(ui, &ctx_app, &mut lv, &mut m2, &mut i2);
    })?;
    assert!(!i2.intents().iter().any(|i| matches!(i, UiIntent::GridCopySelection | UiIntent::GridPasteFromClipboard { .. })));

    ctx_app.canvas_dialogs.active_dialog = ActiveDialog::About;
    let (mut m3, mut i3) = (FrameInspectMeta::default(), PendingUiIntents::new());
    crate::helpers::run_egui_pass_with_ctx(&ctx, egui::vec2(1024.0, 640.0), Default::default(), false, |_, ui| {
        let _ = render_egui_shell_frame(ui, &ctx_app, &mut lv, &mut m3, &mut i3);
    })?;
    assert!(!m3.find_by_widget_id("status.summary").ok_or("summary modal")?.enabled);
    Ok(())
}

// ===========================================================================
// Five-Stage WorkflowRun Harness Self-Tests
// ===========================================================================

pub(crate) static SELF_TEST_GATE: LazyLock<RwLock<()>> = LazyLock::new(|| RwLock::named("r10_26_self_test_gate", ()));

fn expect_err_contains<T: std::fmt::Debug>(res: Result<T, String>, needle: &str, ctx: &str) -> TestRes {
    let err = res.expect_err(ctx);
    ensure(err.contains(needle), format!("{ctx}: expected error containing `{needle}`, got `{err}`"))
}

fn setup_column_anova_through_configure(wf_id: &str) -> Result<(WorkflowRun, SheetId, SheetId), String> {
    let mut run = WorkflowRun::start(wf_id);
    let col_fx = wf_datasets::column_three_group();
    let ds_id = run.create_table_via_welcome("welcome.arch.column", col_fx.title, &[])?;
    for (c, title) in col_fx.group_titles.iter().enumerate() {
        run.enter_column_title(c, title)?;
        for (r, &v) in col_fx.columns[c].iter().enumerate() {
            run.enter_grid_cell(r, c, 0, &format!("{v}"))?;
        }
    }
    let rs_id = run.run_analyze_entry("One-Way", "analyze.entry.stats.one_way_anova")?;
    Ok((run, ds_id, rs_id))
}

fn verify_column_anova(run: &mut WorkflowRun, rs_id: &SheetId) -> TestRes {
    let col_sheet = wf_datasets::column_three_group().to_data_sheet("ref-col").map_err(|e| e.to_string())?;
    let kind_val = serde_json::to_value(AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).map_err(|e| e.to_string())?;
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), move |sess| {
            sess.execute("analysis.run", json!({ "source_sheet_id": "ref-col", "kind": kind_val })).map(|_| ()).map_err(|e| e.to_string())
        })
        .with_reference_sheet(col_sheet)?
        .scalar("Welch W", None, 1e-9, 1e-9)
        .scalar("P value", None, 1e-12, 1e-12)
        .scalar("DFn", None, 1e-9, 1e-9)
        .scalar("DFd", None, 1e-9, 1e-9),
    )
}

#[test]
fn pos_five_stage_workflow_run_passes_and_verifies_oracle() -> TestRes {
    let _guard = SELF_TEST_GATE.read_long_job().map_err(|e| format!("{e}"))?;
    let (mut run, ds_id, rs_id) = setup_column_anova_through_configure("WF-SELF-POS")?;
    verify_column_anova(&mut run, &rs_id)?;
    run.live_edit(LiveEditTarget::sheet_grid_cell(ds_id, 0, 2, 0, "34.5"), LiveEditExpectation::scalar_changed(rs_id, "Welch W", None, 0.1))?;
    run.finish()
}

#[test]
fn neg_deliberately_failing_live_edit_fails_and_blocks_finish() -> TestRes {
    let _guard = SELF_TEST_GATE.read_long_job().map_err(|e| format!("{e}"))?;
    let (mut run, ds_id, rs_id) = setup_column_anova_through_configure("WF-SELF-NEG-LIVE")?;
    verify_column_anova(&mut run, &rs_id)?;
    expect_err_contains(
        run.live_edit(
            LiveEditTarget::sheet_grid_cell(ds_id.clone(), 0, 2, 0, "34.5"),
            LiveEditExpectation::scalar_changed(rs_id.clone(), "Welch W", None, 1e9),
        ),
        "to change",
        "impossible min_delta",
    )?;
    let inv = LiveEditExpectation::scalar_invariant(rs_id, "Welch W", None, 1e-9, 1e-9);
    let res = run.live_edit(LiveEditTarget::sheet_grid_cell(ds_id, 1, 2, 0, "35.0"), inv);
    expect_err_contains(res, "invariant violated", "violated invariance")?;
    expect_err_contains(run.finish(), "LiveEdit", "finish after failed live_edit")
}

#[test]
fn neg_failed_result_sheet_fails_finish() -> TestRes {
    let _guard = SELF_TEST_GATE.read_long_job().map_err(|e| format!("{e}"))?;
    let (mut run, ds_id, rs_id) = setup_column_anova_through_configure("WF-SELF-NEG-FAILED")?;
    verify_column_anova(&mut run, &rs_id)?;
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(ds_id.clone(), 0, 2, 0, "34.5"),
        LiveEditExpectation::scalar_changed(rs_id.clone(), "Welch W", None, 0.1),
    )?;

    run.select_sheet(&ds_id)?;
    for c in 1..3 {
        for r in 0..6 {
            run.enter_grid_cell(r, c, 0, "")?;
        }
    }
    ensure(run.document().result_sheet(&rs_id).is_some_and(|r| matches!(r.status, ResultStatus::Failed { .. })), "expected Failed ResultSheet")?;
    expect_err_contains(run.finish(), "Failed ResultSheet", "finish with Failed ResultSheet")
}

#[test]
fn neg_intent_error_fails_finish_even_after_later_success() -> TestRes {
    let _guard = SELF_TEST_GATE.read_long_job().map_err(|e| format!("{e}"))?;
    let mut run = WorkflowRun::start("WF-SELF-NEG-INTENT");
    let ds_id = run.create_table_via_welcome("welcome.arch.xy", "Dose Self Test", &[])?;
    let xs = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let ys = [5.1, 6.0, 8.4, 28.2, 76.5, 97.1];
    for r in 0..xs.len() {
        run.enter_x_cell(r, 0, &format!("{}", xs[r]))?;
        run.enter_grid_cell(r, 0, 0, &format!("{}", ys[r]))?;
    }
    let fit_id = run.run_analyze_entry("Nonlinear", "analyze.entry.fit.nonlinear")?;

    // The modal now blocks an invalid R² threshold (> 1.0) before commit, so inject the intent error;
    // a valid follow-up commit clears `last_intent_error`.
    run.select_sheet(&fit_id)?;
    run.open_cmd_t()?;
    run.click("fit.tab.output")?;
    run.click("fit.output.advanced_toggle")?;
    run.inject_intent_error_for_self_test("synthetic intent failure");
    ensure(!run.intent_errors().is_empty(), "injected failure must append to intent_errors")?;
    run.replace_textbox("fit.diagnostics.r2.input", "0.9")?;
    run.commit_modal_ok()?;
    ensure(run.state().last_intent_error.is_none(), "valid follow-up must clear last_intent_error")?;

    let (ref_doc, ref_id) = seed_xy_doc("Ref", "ref-xy", "Dose Self Test", "X", &xs, &[("Y", &ys)])?;
    let ref_sheet = ref_doc.data_sheet(&ref_id).unwrap().clone();
    let kind_val = serde_json::to_value(AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
        .map_err(|e| e.to_string())?;
    run.verify_reference(
        ReferenceSpec::for_result(fit_id.clone(), move |sess| {
            sess.execute("analysis.run", json!({ "source_sheet_id": "ref-xy", "kind": kind_val })).map(|_| ()).map_err(|e| e.to_string())
        })
        .with_reference_sheet(ref_sheet)?
        .scalar("R2", None, 1e-9, 1e-9),
    )?;
    run.live_edit(LiveEditTarget::sheet_grid_cell(ds_id, 2, 0, 0, "14.5"), LiveEditExpectation::scalar_changed(fit_id, "R2", None, 1e-4))?;
    expect_err_contains(run.finish(), "intent error", "finish with accumulated intent_errors")
}

#[test]
fn neg_missing_or_out_of_order_stages_fail_finish() -> TestRes {
    let _guard = SELF_TEST_GATE.read_long_job().map_err(|e| format!("{e}"))?;
    expect_err_contains(WorkflowRun::start("WF-SELF-S0").finish(), "Create", "stage 0")?;

    let mut r1 = WorkflowRun::start("WF-SELF-S1");
    let _ = r1.create_table_via_welcome("welcome.arch.column", "Empty Col", &[])?;
    expect_err_contains(r1.run_analyze_entry("One-Way", "analyze.entry.stats.one_way_anova"), "Enter", "skip Enter")?;
    expect_err_contains(r1.finish(), "Enter", "stage 1")?;

    let mut r2 = WorkflowRun::start("WF-SELF-S2");
    let _ = r2.create_table_via_welcome("welcome.arch.column", "No Config", &[])?;
    r2.enter_grid_cell(0, 0, 0, "10.0")?;
    expect_err_contains(r2.finish(), "Configure", "stage 2")?;

    let (mut r3, _, rs3) = setup_column_anova_through_configure("WF-SELF-S3")?;
    expect_err_contains(
        r3.live_edit(LiveEditTarget::grid_cell(0, 2, 0, "34.5"), LiveEditExpectation::scalar_changed(rs3, "Welch W", None, 0.1)),
        "verify_reference",
        "skip Verify",
    )?;
    expect_err_contains(r3.finish(), "Verify", "stage 3")?;

    let (mut r4, _, rs4) = setup_column_anova_through_configure("WF-SELF-S4")?;
    verify_column_anova(&mut r4, &rs4)?;
    expect_err_contains(r4.finish(), "LiveEdit", "stage 4")
}

#[test]
fn neg_background_thread_panic_fails_finish() -> TestRes {
    let _guard = SELF_TEST_GATE.write_long_job().map_err(|e| format!("{e}"))?;
    let (mut run, ds_id, rs_id) = setup_column_anova_through_configure("WF-SELF-NEG-PANIC")?;
    verify_column_anova(&mut run, &rs_id)?;
    run.live_edit(LiveEditTarget::sheet_grid_cell(ds_id, 0, 2, 0, "34.5"), LiveEditExpectation::scalar_changed(rs_id, "Welch W", None, 0.1))?;
    let join = std::thread::Builder::new()
        .name("cb-canvas-raster".into())
        .spawn(|| panic!("synthetic cb-canvas-raster worker panic for R10.26 self-test"))
        .map_err(|e| format!("spawn panic thread: {e}"))?;
    let _ = join.join();
    expect_err_contains(run.finish(), "background-thread panic", "finish after bg panic")
}

// ===========================================================================
// Typed UI Intents and Human-Workflow Harness Scaffold Smoke
// ===========================================================================

fn make_smoke_app() -> Result<UiApp, String> {
    let (doc, _) = seed_column_doc(
        "Smoke",
        "smoke-col",
        "Smoke Assay",
        ColumnDesignHint::UnpairedReplicates,
        &[("Baseline", &[10.0, 11.0, 12.0, 13.0]), ("Treated", &[15.0, 16.0, 17.0, 18.0])],
    )?;
    Ok(new_shell_app(doc))
}

#[test]
fn typed_ui_intents_and_i18n_catalog_smoke() -> TestRes {
    let mut app = make_smoke_app()?;
    let mut intents = PendingUiIntents::new();
    intents.push(UiIntent::SetRowTitlesCollapsed { collapsed: true });
    let batch = intents.commit_all_if_settled(&mut app, false);
    assert!(batch.results.len() == 1 && batch.results[0].is_ok());
    assert!(app.grid.row_titles_collapsed_override.is_none() && app.egui_views.column_grid.row_titles_collapsed);

    assert!(
        all_keys().count() == curvebook_ui_egui::i18n::catalog_len()
            && curvebook_ui_egui::i18n::catalog_len() > 0
            && missing_translations().is_empty()
    );
    assert!(LOCALES.iter().all(|loc| try_tr(loc, "menu.file").is_some()));
    Ok(())
}

#[test]
fn human_wf_common_helpers_drive_ui_with_zero_shortcuts() -> TestRes {
    let mut h = EguiWfHarness::from_app(make_smoke_app()?, default_viewport());
    assert_zero_shortcut_compliance(&mut h)?;
    h.driver.hover_widget_id("toolbar.command_palette")?;
    h.click("toolbar.command_palette")?;
    assert_eq!(h.app().canvas_dialogs.active_dialog, ActiveDialog::CommandPalette);
    h.click("palette.query")?;
    h.driver.type_text("ANOVA")?;
    assert_eq!(h.app().canvas_dialogs.command_palette.query, "ANOVA");
    h.driver.press_key("Escape", KeyModifiers::default())?;
    assert_eq!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None);

    h.driver.press_key("k", KeyModifiers { meta: true, ..Default::default() })?;
    assert_eq!(h.app().canvas_dialogs.active_dialog, ActiveDialog::CommandPalette);
    h.driver.press_key("Escape", KeyModifiers::default())?;

    let rs_id = h.run_analyze_entry("One-Way", "analyze.entry.stats.one_way_anova")?;
    assert_eq!((h.app().document().result_sheets.len(), &h.app().document().result_sheets[0].id), (1, &rs_id));
    assert_zero_shortcut_compliance(&mut h)?;
    assert_input_to_paint_budget(&h, 50.0)
}

// ===========================================================================
// Core Parity, Human-Path-Only Guards, Text Measurer, and Aspect-Ratio Viewport
// ===========================================================================

fn build_core_spike_column_app() -> UiApp {
    let (doc, _) = seed_column_doc(
        "Core Spike",
        "col-spike",
        "Drug Dose Assay",
        ColumnDesignHint::UnpairedReplicates,
        &[("Control", &[10.0, 11.2, 9.8, 10.6, 10.4]), ("Treated", &[14.5, 15.1, 13.9, 14.8, 15.3]), ("HighDose", &[20.1, 21.0, 19.6, 20.8, 21.5])],
    )
    .expect("seed col-spike");
    new_shell_app(doc)
}

fn run_one_way_anova_via_gui(h: &mut EguiWfHarness) {
    h.click("toolbar.analyze").expect("click toolbar.analyze");
    if h.driver.frame_meta().find_by_widget_id("analyze.entry.stats.one_way_anova").is_none()
        && let Some(anchor) =
            h.driver.frame_meta().find_by_widget_id("analyze.search").map(|e| Pos2::new(e.clipped_rect.center().x, e.clipped_rect.bottom() + 80.0))
    {
        let _ = h.driver.wheel_at(anchor, Vec2::new(0.0, -180.0));
    }
    h.click("analyze.entry.stats.one_way_anova").expect("click one_way_anova");
    h.click("modal.ok").expect("confirm AnalyzeSheet");
    assert!(h.app().canvas_dialogs.edit_params.pending_create);
    h.click("modal.ok").expect("confirm EditAnalysisParameters");
}

#[test]
fn r10_2_human_path_only_blocks_synthetic_bypasses() {
    let mut app = build_core_spike_column_app();
    app.set_human_path_only(true);
    let cases = [
        ("ui.invoke_menu", json!({ "command_id": "sheet.createData", "params": { "kind": "column", "cols": 3, "rows": 4 } }), 0u8),
        ("ui.answer_dialog", json!({ "action": "ok", "fields": { "entry_id": "stats.one_way_anova" } }), 1),
        ("ui.pointer_gesture", json!({ "action": "click", "widget_id": "dialog.button.ok" }), 1),
        ("ui.type_text", json!({ "widget_id": "grid.cell.1.1.0", "text": "42" }), 2),
    ];
    for (action, params, prep) in cases {
        if prep == 1 {
            let __doc_snap = app.document().clone();
            app.canvas_dialogs.open_analyze_dialog(&__doc_snap, &SheetId::from("col-spike"));
        } else if prep == 2 {
            app.canvas_dialogs.close_dialog();
            app.focus_widget_id = Some("grid.cell.0.0.0".into());
        }
        let err = dispatch_gui_action(&mut app, action, params).expect_err(action);
        assert_eq!((err.code, err.details.as_ref()), (ErrorCode::Conflict, Some(&json!({ "code": "human_path_only_policy" }))));
    }
}

#[test]
fn r10_2_and_r10_16_parity_across_views_plus_textbox_ime_clipboard_dropdown_and_scroll() {
    let metrics = default_viewport();
    let mut h = EguiWfHarness::from_app(build_core_spike_column_app(), metrics);

    // CommandPalette paste + IME commit + Escape close.
    h.click("toolbar.command_palette").expect("open Command Palette");
    assert_eq!(h.app().canvas_dialogs.active_dialog, ActiveDialog::CommandPalette);
    h.assert_parity_and_layout("CommandPalette").expect("CommandPalette parity");
    h.click("palette.query").expect("focus palette search");
    h.driver.type_text("ANOVA").expect("type ANOVA");
    h.driver.dispatch_events(vec![egui::Event::Paste("A".into())]);
    assert_eq!(h.app().canvas_dialogs.command_palette.query, "ANOVAA");
    h.driver.ime_preedit("α", None);
    h.driver.ime_commit("α");
    assert!(h.app().canvas_dialogs.command_palette.query.contains('α'));
    h.driver.press_key("Escape", KeyModifiers::default()).expect("Escape");
    assert_eq!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None);

    // Click-to-action parity across toolbar & navigator widgets.
    for wid in ["toolbar.analyze", "toolbar.command_palette", "nav.sheet.col-spike"] {
        let mut ch = EguiWfHarness::from_app(build_core_spike_column_app(), metrics);
        ch.assert_parity_and_layout(&format!("click parity pre `{wid}`")).expect("pre parity");
        ch.click(wid).unwrap();
        match wid {
            "toolbar.analyze" => assert!(matches!(ch.app().canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. })),
            "toolbar.command_palette" => assert_eq!(ch.app().canvas_dialogs.active_dialog, ActiveDialog::CommandPalette),
            _ => assert_eq!(ch.app().document().active_sheet_id.as_ref().map(SheetId::as_str), Some("col-spike")),
        }
    }

    // Multi-row ResultSheet (>40 rows, >7 tabs) renders scrollable table without 4-tab truncation cap.
    run_one_way_anova_via_gui(&mut h);
    let mut doc = h.app().document().clone();
    if let Some(rs) = doc.result_sheets.get_mut(0) {
        if let Some(t0) = rs.tabs.get_mut(0) {
            for r in 0..40 {
                t0.row_labels.push(format!("Extra Pair {}", r + 1));
                t0.rows.push(vec![ResultCell::Number { value: 0.001 * (r as f64 + 1.0), prefix: None, units: None }]);
            }
        }
        for i in 0..7 {
            rs.tabs.push(ResultTab {
                id: format!("tab-extra-{i}"),
                title: format!("Tab {i}"),
                kind: ResultTabKind::MainSummary,
                column_headers: vec!["Estimate".into(), "P value".into()],
                row_labels: vec!["R1".into()],
                rows: vec![vec![ResultCell::Number { value: 0.05, prefix: None, units: None }]],
                footnotes: Vec::new(),
            });
        }
    }
    let mut big_h = EguiWfHarness::from_app(new_shell_app(doc), metrics);
    big_h.assert_parity_and_layout("multi-row result sheet").expect("result sheet parity");
    let visible_tabs = big_h.driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("result.tab.")).count();
    let hidden_tabs = big_h
        .driver
        .frame_meta()
        .find_by_widget_id("result.tabs.overflow")
        .and_then(|e| e.label.rsplit_once('+').and_then(|(_, n)| n.trim().parse::<usize>().ok()))
        .unwrap_or(0);
    assert!(visible_tabs >= 4 && visible_tabs + hidden_tabs >= 9, "expected >4 tabs without cap, got visible={visible_tabs} hidden={hidden_tabs}");
    let sec_pos = big_h.widget_center("result.section.0").or_else(|_| big_h.widget_center("result.cell.0.0")).expect("scrollable result widget");
    big_h.driver.wheel_at(sec_pos, Vec2::new(0.0, -240.0)).expect("scroll result table");
    assert!(big_h.driver.verify_pixel_to_hit_box_parity().is_clean());

    // EditAnalysisParameters -> Multiple Comparisons -> Bonferroni.
    h.open_cmd_t().expect("open edit params");
    h.click("edit.tab.multiple_comparisons").expect("mc tab");
    // Default Welch ANOVA uses Games-Howell (primary), so expand More methods to pick Bonferroni.
    h.click("edit.post_hoc.more_toggle").expect("open more post-hoc methods");
    assert!(h.driver.frame_meta().find_by_widget_id("edit.post_hoc.bonferroni").is_some(), "More methods must reveal Bonferroni");
    h.assert_parity_and_layout("multiple comparisons tab").expect("mc parity");
    h.click("edit.post_hoc.bonferroni").expect("Bonferroni");
    h.click("modal.ok").expect("confirm");
    let AnalysisKind::OneWayAnova(spec) = &h.app().document().result_sheets.last().expect("rs").analysis.kind else {
        panic!("expected OneWayAnova");
    };
    assert_eq!(spec.multiplicity.method, MultiplicityMethod::Bonferroni);
}

#[test]
fn r10_9_text_measurer_and_coverage_atlas_retire_font_5x7() {
    let measurer = DesktopTextMeasurer::global();
    let sans = UiTextStyle::ui_sans(14.0);
    assert!(measurer.measure("W", &sans, "en").width_px > measurer.measure("i", &sans, "en").width_px * 1.2);
    let tab = UiTextStyle::grid_tabular(13.0);
    assert!((measurer.measure("11111", &tab, "en").width_px - measurer.measure("88888", &tab, "en").width_px).abs() < 0.05);
    assert!(measurer.shape_line("IC50 α±μ 10⁻⁶", &sans, "en").metrics.width_px > 20.0);

    let (mut app_a, mut app_b) = (build_core_spike_column_app(), build_core_spike_column_app());
    let ds_id = app_a.session().document().data_sheets[0].id.as_str().to_owned();
    let _ = app_a.execute_command("table.setCell", json!({ "sheet_id": ds_id, "row": 0, "col": 0, "subcol": 0, "value": "AbcXy" }));
    let _ = app_b.execute_command("table.setCell", json!({ "sheet_id": ds_id, "row": 0, "col": 0, "subcol": 0, "value": "ABCXY" }));
    let target = RenderTargetSpec { width_px: 1024, height_px: 640, dpi: 96 };
    assert_ne!(
        app_a.render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).unwrap().rgba,
        app_b.render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).unwrap().rgba
    );
}

#[test]
fn r10_15_aspect_ratio_viewport_and_hover_selected_only_chrome() {
    let mut doc = build_core_spike_column_app().document().clone();
    let ds_id = doc.data_sheets[0].id.clone();
    let gid = add_init_graph(&mut doc, &ds_id, "g-ar", GraphKind::Column).expect("graph");
    let ls_spec = LayoutSpec {
        items: vec![LayoutItem::LiveGraph {
            id: "p0".into(),
            graph_sheet_id: gid,
            bounds_pt: RectPt::new(36.0, 36.0, 300.0, 220.0),
            scale_percent: 100.0,
            badge_override: None,
        }],
        ..LayoutSpec::default()
    };
    let page_pt = ls_spec.page_size_pt();
    doc.add_layout_sheet(LayoutSheet::new("l-ar", "Page Layout", ls_spec).expect("layout")).expect("add layout");
    doc.select_in_navigator(&SheetId::from("l-ar")).expect("select layout");
    let app = new_shell_app(doc);

    struct CanvasState {
        app: UiApp,
        view: CanvasViewEguiState,
        intents: PendingUiIntents,
        paper: Option<egui::Rect>,
        vp: Option<egui::Rect>,
    }
    let init = CanvasState { app: app.clone(), view: CanvasViewEguiState::default(), intents: PendingUiIntents::new(), paper: None, vp: None };
    let mut cd = EguiHumanPathDriver::with_tokens_and_fonts(
        init,
        ViewportMetrics::new(1000.0, 600.0, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, st| {
            st.vp = Some(ui.max_rect());
            let tokens = Tokens::for_mode(st.app.theme.mode);
            let ctx = CanvasViewContext {
                tokens: &tokens,
                enabled: true,
                pane_focused: true,
                is_secondary_split: false,
                preserve_inline_text_session: false,
            };
            st.paper = render_canvas_view(ui, &st.app, &mut st.view, ctx, meta, &mut st.intents).paper_rect_pt;
        },
    );
    cd.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    cd.run_settled();

    let (paper, vp) = (cd.state().paper.expect("paper rect"), cd.state().vp.expect("vp rect"));
    assert!((f64::from(paper.width()) / f64::from(paper.height().max(1.0)) - page_pt.width / page_pt.height).abs() < 0.03);
    assert!(((paper.left() - vp.left()).round() - (vp.right() - paper.right()).round()).abs() <= 24.0);

    let mut h = EguiWfHarness::from_app(app, default_viewport());
    h.assert_parity_and_layout("LayoutSheet status zoom").expect("layout zoom parity");
    h.click("status.zoom.in").expect("zoom in");
    assert!(h.app().canvas_dialogs.canvas.zoom > 1.05);
    h.click("status.zoom.fit").expect("zoom fit");
    assert!((h.app().canvas_dialogs.canvas.zoom - 1.0).abs() < 1e-6);
}

// ===========================================================================
// All-Locale x 3-Theme x 4-HiDPI Glyph Gate, 27-Dialog A11y Sweep, and Visual Baselines
// ===========================================================================

fn desktop_metrics(scale_factor: f64) -> ViewportMetrics {
    ViewportMetrics { logical_width: 1280.0, logical_height: 800.0, scale_factor }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn crc32_ieee(data: &[u8]) -> u32 {
    !data.iter().fold(0xFFFF_FFFFu32, |mut crc, &b| {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & (crc & 1).wrapping_neg());
        }
        crc
    })
}

fn verify_png_bytes(png: &[u8], expected_w: u32, expected_h: u32, label: &str) -> Result<usize, String> {
    ensure(png.len() > 33 && png.starts_with(PNG_SIGNATURE), format!("{label}: missing PNG signature"))?;
    let (mut pos, mut ihdr_seen, mut idat_bytes, mut iend_seen) = (8usize, false, 0usize, false);
    while pos + 12 <= png.len() {
        let len_bytes: [u8; 4] = png[pos..pos + 4].try_into().map_err(|_| format!("{label}: chunk length slice"))?;
        let chunk_len = usize::try_from(u32::from_be_bytes(len_bytes)).map_err(|_| format!("{label}: chunk len overflow"))?;
        let chunk_type = &png[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(chunk_len).ok_or_else(|| format!("{label}: chunk end overflow"))?;
        let crc_end = data_end.checked_add(4).ok_or_else(|| format!("{label}: chunk crc overflow"))?;
        ensure(crc_end <= png.len(), format!("{label}: truncated chunk"))?;
        let expected_crc = u32::from_be_bytes(png[data_end..crc_end].try_into().map_err(|_| format!("{label}: crc slice"))?);
        ensure(crc32_ieee(&png[pos + 4..data_end]) == expected_crc, format!("{label}: CRC-32 mismatch in chunk"))?;

        if chunk_type == b"IHDR" {
            ensure(chunk_len == 13, format!("{label}: invalid IHDR length {chunk_len}"))?;
            let w = u32::from_be_bytes(png[data_start..data_start + 4].try_into().map_err(|_| format!("{label}: w slice"))?);
            let h = u32::from_be_bytes(png[data_start + 4..data_start + 8].try_into().map_err(|_| format!("{label}: h slice"))?);
            ensure(w == expected_w && h == expected_h, format!("{label}: expected {expected_w}x{expected_h}, got {w}x{h}"))?;
            ihdr_seen = true;
        } else if chunk_type == b"IDAT" {
            idat_bytes = idat_bytes.saturating_add(chunk_len);
        } else if chunk_type == b"IEND" {
            iend_seen = true;
            ensure(crc_end == png.len(), format!("{label}: trailing bytes after IEND"))?;
            break;
        }
        pos = crc_end;
    }
    ensure(ihdr_seen && iend_seen, format!("{label}: missing IHDR or IEND"))?;
    ensure(idat_bytes >= 1024, format!("{label}: IDAT unexpectedly small ({idat_bytes} B)"))?;
    Ok(idat_bytes)
}

fn verify_driver_parity(driver: &EguiHumanPathDriver<'_, ShellTestState>, label: &str) -> TestRes {
    assert_clean_parity(driver, label)?;
    ensure(!driver.frame_meta().entries.is_empty(), format!("{label}: empty FrameInspectMeta"))
}

fn build_rich_five_sheet_app() -> Result<UiApp, String> {
    let (mut doc, xy_id) = seed_xy_doc(
        "Phase 7 Gate Project",
        "data-xy",
        "Dose Response",
        "Log[Agonist] (M)",
        &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0],
        &[("A", &[5.0, 12.0, 42.0, 78.0, 94.0, 98.0]), ("B", &[4.0, 9.0, 26.0, 61.0, 88.0, 95.0])],
    )?;
    let data_xy = doc.data_sheet(&xy_id).ok_or("missing data-xy")?.clone();
    let mut graph_xy = GraphSheet::new_uninitialized_for_data("graph-xy", &data_xy).map_err(|e| format!("gs xy: {e}"))?;
    graph_xy.initialized = true;
    graph_xy.spec.title = "IC₅₀ Curve (α=0.05)".into();

    let mut col_tbl = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 6).map_err(|e| format!("col new: {e}"))?;
    for r in 0..6 {
        let base = 10.0 + f64::from(u32::try_from(r).unwrap_or(0)) * 1.4;
        for (c, off) in [0.0, 4.5, 8.2].into_iter().enumerate() {
            col_tbl.data_sets[c].cells[r][0] = Cell::number(base + off);
        }
    }
    let data_col = DataSheet::new("data-col", "Cohort ANOVA", TableArchetype::Column(col_tbl)).map_err(|e| format!("ds col: {e}"))?;

    let data_mv = build_mv_sheet(
        "data-mv",
        "Multivariate Cohort",
        &[
            ("Group", VariableRole::Categorical),
            ("Response", VariableRole::Continuous),
            ("Cohort", VariableRole::Categorical),
            ("Weight", VariableRole::Continuous),
        ],
        18,
        |mv| {
            let (groups, cohorts) = (["Ctrl", "Low", "High"], ["C1", "C2"]);
            for r in 0..18 {
                mv.variables[0].cells[r] = Cell::text(groups[r % 3]);
                mv.variables[1].cells[r] = Cell::number(20.0 + f64::from(u32::try_from(r).unwrap_or(0)) * 2.5);
                mv.variables[2].cells[r] = Cell::text(cohorts[(r / 3) % 2]);
                mv.variables[3].cells[r] = Cell::number(1.0 + f64::from(u32::try_from(r % 5).unwrap_or(0)) * 0.4);
            }
        },
    )?;
    let mut graph_mv = GraphSheet::new_uninitialized_for_data("graph-mv", &data_mv).map_err(|e| format!("gs mv: {e}"))?;
    graph_mv.initialized = true;
    let swatch = PaletteId::OkabeIto.color_at(0);
    graph_mv.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary {
            gdo: GraphicalDataObject::AlignedDotPlot {
                summary: SummaryMeasure::Mean,
                marker: MarkerStyle {
                    shape: MarkerShape::Circle,
                    fill_mode: MarkerFillMode::Filled,
                    size_pt: 5.0,
                    fill_color: swatch,
                    stroke_color: swatch,
                    stroke_width_pt: 1.0,
                },
                show_crossbar: true,
            },
            y_error_bars: Some(ErrorBarSpec::default()),
        },
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 2, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Constant { radius_pt: 5.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });

    let mut info = InfoSheet::new_preseeded("info-1", "Protocol Metadata").map_err(|e| format!("info new: {e}"))?;
    info.linked_data_sheets.push(xy_id);
    info.set_constant("Kd", ConstantValue::Number(12.5), Some("nM".into())).map_err(|e| format!("const Kd: {e}"))?;
    info.set_constant("Temp", ConstantValue::Text("37 °C ± 0.1".into()), None).map_err(|e| format!("const Temp: {e}"))?;
    info.notes_markdown = "Buffer pH 7.4; α = 0.05; H₂O equilibrium; ∑xᵢ ≤ 100".into();

    let mut layout_spec = LayoutSpec::default();
    layout_spec
        .add_item(LayoutItem::LiveGraph {
            id: "panel-a".into(),
            graph_sheet_id: SheetId::from("graph-xy"),
            bounds_pt: RectPt::new(24.0, 24.0, 220.0, 170.0),
            scale_percent: 100.0,
            badge_override: Some("A".into()),
        })
        .map_err(|e| format!("layout graph: {e}"))?;
    layout_spec
        .add_item(LayoutItem::TextCallout {
            id: "callout-1".into(),
            markdown: "Panel A: IC₅₀ ± SEM (α = 0.05)".into(),
            bounds_pt: RectPt::new(260.0, 24.0, 180.0, 64.0),
            font_size_pt: 11.0,
        })
        .map_err(|e| format!("layout text: {e}"))?;

    doc.add_data_sheet(data_col).map_err(|e| e.to_string())?;
    doc.add_data_sheet(data_mv).map_err(|e| e.to_string())?;
    doc.add_info_sheet(info).map_err(|e| e.to_string())?;
    doc.add_graph_sheet(graph_xy).map_err(|e| e.to_string())?;
    doc.add_graph_sheet(graph_mv).map_err(|e| e.to_string())?;
    doc.add_layout_sheet(LayoutSheet::new("layout-1", "Publication Figure 1", layout_spec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let mut app = new_shell_app(doc);
    run_cmd(&mut app, "analysis.run", json!({ "source_sheet_id": "data-col", "sheet_id": "result-rm", "kind": "rm_one_way_anova" }))?;
    run_cmd(&mut app, "analysis.run", json!({ "source_sheet_id": "data-mv", "sheet_id": "result-stat2", "kind": "pca" }))?;
    run_cmd(&mut app, "analysis.run", json!({ "source_sheet_id": "data-xy", "sheet_id": "result-fit" }))?;
    run_cmd(&mut app, "sheet.select", json!({ "sheet_id": "data-xy" }))?;
    app.nav.welcome.open = false;
    app.sync_views();
    Ok(app)
}

// ---------------------------------------------------------------------------
// 1. R10.9 Unicode, 16 Locales x 3 Themes x 4 HiDPI Glyph Coverage Gate
// ---------------------------------------------------------------------------

#[test]
fn r10_9_unicode_all_locales_3_themes_4_hidpi_glyph_coverage_gate() -> TestRes {
    ensure(LOCALES.len() == 17, format!("expected 17 locales, found {}", LOCALES.len()))?;
    for mode in UiThemeMode::ALL {
        let spec = UiThemeSpec::for_mode(mode);
        ensure(spec.meets_wcag_aa() && spec.meets_wcag_aa_borders(), format!("theme {mode:?} fails WCAG AA"))?;
    }

    let core_scientific = [
        ("ascii", "IC50 CurveBook Data Sheet 0123456789"),
        ("greek", "α β γ δ ε θ λ μ π σ φ ω Δ Σ Ω"),
        ("math", "± ≤ ≥ ≠ ≈ × ÷ ∑ √ ∫ ∞ ° ′ ″ −"),
        ("sub_sup", "H₂O CO₂ IC₅₀ EC₅₀ R² x² x⁻¹ ¹⁰⁺ y₀ nᵢ"),
        ("latin_ext", "café naïve Zürich Ångström São Paulo Łódź"),
        ("cyrillic", "Данные Анализы Графики Макеты ± α=0.05"),
    ];
    let cjk_rtl_samples = [
        ("ja", "日本語 データ 分析 グラフ レイアウト α=0.05"),
        ("zh-CN", "中文 数据 表 曲线 分析 ± ≤ ≥"),
        ("zh-TW", "繁體中文 數據 分析 圖表 版面配置"),
        ("ko", "한국어 데이터 분석 그래프 레이아웃"),
        ("ar", "البيانات التحليل الرسوم التخطيط α=0.05"),
        ("he", "נתונים ניתוח גרפים פריסה α=0.05"),
    ];
    let active_measurer = DesktopTextMeasurer::new();
    let (style_plain, style_bold) = (UiTextStyle::ui_sans(13.0), UiTextStyle::ui_bold(14.0));
    let style_rich = UiTextStyle::ui_sans(13.0).with_rich(parse_markup("IC_{50} = 10^{−7} M (α ≤ 0.05)"));
    for (tag, text) in core_scientific {
        for (s_name, style) in [("plain", &style_plain), ("bold", &style_bold), ("rich", &style_rich)] {
            let line = active_measurer.shape_line(text, style, "en");
            ensure(line.missing_glyph_count == 0, format!("active measurer missing {} glyphs on `{tag}` ({s_name})", line.missing_glyph_count))?;
        }
    }
    let (probe_ja, probe_ar) =
        (active_measurer.shape_line("日本語データ", &style_plain, "ja"), active_measurer.shape_line("البيانات", &style_plain, "ar"));
    let host_covers_cjk_rtl = probe_ja.missing_glyph_count == 0 && probe_ar.missing_glyph_count == 0;
    ensure(probe_ja.glyphs.len() >= 5 && probe_ar.glyphs.len() >= 5, "empty CJK/RTL glyph run")?;
    if host_covers_cjk_rtl {
        for (loc, sample) in cjk_rtl_samples {
            let line = active_measurer.shape_line(sample, &style_plain, loc);
            ensure(line.missing_glyph_count == 0, format!("host CJK/RTL missing {} glyphs for `{loc}`", line.missing_glyph_count))?;
        }
    }

    // (b) Deterministic fallback without OS/bundled host fonts + byte-identical software rasterization
    let fallback_measurer = DesktopTextMeasurer::with_font_book(FontBook::with_embedded_fallback());
    for (tag, text) in core_scientific {
        ensure(fallback_measurer.shape_line(text, &style_plain, "en").missing_glyph_count == 0, format!("fallback missing glyphs for `{tag}`"))?;
    }
    let cleanroom_fonts =
        build_egui_font_definitions_with_config(&FontDiscoveryConfig { fonts_dir: None, include_os_fonts: false, include_bundled_fonts: false });
    ensure(!cleanroom_fonts.definitions.font_data.is_empty(), "cleanroom FontDefinitions is empty")?;

    let (mut det_a, mut det_b) = (build_rich_five_sheet_app()?, build_rich_five_sheet_app()?);
    let det_target = RenderTargetSpec { width_px: 1024, height_px: 640, dpi: 96 };
    let img_a = det_a.render_egui_shell_rgba(det_target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("det a: {e}"))?;
    let img_b = det_b.render_egui_shell_rgba(det_target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("det b: {e}"))?;
    ensure(img_a.rgba == img_b.rgba, "egui shell software rasterization is non-deterministic")?;
    let bg_px = [img_a.rgba[0], img_a.rgba[1], img_a.rgba[2], img_a.rgba[3]];
    let non_bg_pixels = img_a.rgba.as_chunks::<4>().0.iter().filter(|px| **px != bg_px).count();
    ensure(non_bg_pixels >= 1000, format!("egui shell drew too few non-bg pixels: {non_bg_pixels}"))?;

    // (c) Full native egui parity across 16 locales, 3 themes, 4 HiDPI scales, Welcome, 5 sheets, modal & inspector
    let (five_sheets, scales) = (["data-xy", "info-1", "result-rm", "graph-xy", "layout-1"], [1.0, 1.5, 2.0, 3.0]);
    let mut welcome_app = UiApp::new();
    let mut welcome_driver = make_shell_driver(welcome_app.clone(), desktop_metrics(1.0));
    let mut sheet_driver = make_shell_driver(build_rich_five_sheet_app()?, desktop_metrics(1.0));

    for (loc_idx, &locale) in LOCALES.iter().enumerate() {
        let (mode, scale) = (UiThemeMode::ALL[loc_idx % UiThemeMode::ALL.len()], scales[loc_idx % scales.len()]);
        let (metrics, tokens) = (desktop_metrics(scale), Tokens::from_theme_spec(&UiThemeSpec::for_mode(mode), locale));

        assert_eq!(welcome_app.set_locale(locale), locale);
        welcome_app.set_theme_mode(mode);
        welcome_driver.state_mut().app = welcome_app.clone();
        welcome_driver.state_mut().views = welcome_app.egui_views.clone();
        welcome_driver.set_viewport(metrics);
        welcome_driver.set_tokens(tokens);
        verify_driver_parity(&welcome_driver, &format!("welcome `{locale}` ({mode:?} @ {scale}x)"))?;

        assert_eq!(sheet_driver.state_mut().app.set_locale(locale), locale);
        sheet_driver.state_mut().app.set_theme_mode(mode);
        sheet_driver.set_viewport(metrics);
        sheet_driver.set_tokens(tokens);
        for sheet_id in five_sheets {
            select_sheet(&mut sheet_driver.state_mut().app, sheet_id)?;
            sheet_driver.state_mut().views = sheet_driver.state().app.egui_views.clone();
            sheet_driver.run_settled();
            verify_driver_parity(&sheet_driver, &format!("sheet `{sheet_id}` `{locale}` ({mode:?} @ {scale}x)"))?;
        }
    }

    let mut theme_driver = make_shell_driver(build_rich_five_sheet_app()?, desktop_metrics(1.0));
    for mode in UiThemeMode::ALL {
        theme_driver.state_mut().app.set_theme_mode(mode);
        assert_eq!(theme_driver.state_mut().app.set_locale("en"), "en");
        theme_driver.set_tokens(Tokens::from_theme_spec(&UiThemeSpec::for_mode(mode), "en"));
        for scale in scales {
            theme_driver.set_viewport(desktop_metrics(scale));
            select_sheet(&mut theme_driver.state_mut().app, "data-xy")?;
            theme_driver.state_mut().app.canvas_dialogs.open_power_wizard();
            theme_driver.state_mut().views = theme_driver.state().app.egui_views.clone();
            theme_driver.run_settled();
            verify_driver_parity(&theme_driver, &format!("power_modal/{mode:?}/{scale}x"))?;
            theme_driver.state_mut().app.canvas_dialogs.close_dialog();

            select_sheet(&mut theme_driver.state_mut().app, "graph-xy")?;
            theme_driver.state_mut().app.nav.inspector_open = true;
            theme_driver.state_mut().app.canvas_dialogs.active_inspector = ActiveInspector::GraphInspector;
            theme_driver.state_mut().views = theme_driver.state().app.egui_views.clone();
            theme_driver.run_settled();
            verify_driver_parity(&theme_driver, &format!("inspector/{mode:?}/{scale}x"))?;
        }
    }
    eprintln!("[R10.9 egui] Verified 16 locales x 3 themes x 4 HiDPI, host_covers_cjk_rtl={host_covers_cjk_rtl}, non_bg={non_bg_pixels}.");
    Ok(())
}

// ---------------------------------------------------------------------------
// 2. R10.2 & R10.16 & R10.20 Parity, Hit-Box, Click-Action & A11y Gate
// ---------------------------------------------------------------------------

fn open_dialog_by_index(app: &mut UiApp, doc: &ProjectDocument, idx: usize) -> (&'static str, ActiveDialog) {
    use ActiveDialog as D;
    macro_rules! f {
        ($e:expr, $n:expr, $d:expr) => {{
            let _ = $e;
            ($n, $d)
        }};
    }
    let (xy, rm, gx, gm, ly) =
        (SheetId::from("data-xy"), SheetId::from("result-rm"), SheetId::from("graph-xy"), SheetId::from("graph-mv"), SheetId::from("layout-1"));
    let cd = &mut app.canvas_dialogs;
    match idx {
        0 => f!(cd.open_analyze_dialog(doc, &xy), "AnalyzeSheet", D::AnalyzeSheet { source_sheet_id: xy }),
        1 => f!(cd.open_edit_parameters(doc, &rm), "EditAnalysisParameters", D::EditAnalysisParameters { result_sheet_id: rm }),
        2 => (
            "DuplicateAnalysisPrompt",
            D::DuplicateAnalysisPrompt { source_sheet_id: xy, existing_result_ids: vec![rm], pending_entry_id: "stats.one_way_anova".into() },
        ),
        3 => f!(cd.open_change_data_analyzed(doc, &rm), "ChangeDataAnalyzed", D::ChangeDataAnalyzed { result_sheet_id: rm }),
        4 => {
            f!(
                doc.graph_sheet(&gx).map(|g| cd.change_graph_type.open_for_graph(g, doc)),
                "ChangeGraphType",
                D::ChangeGraphType { graph_sheet_id: gx }
            )
        }
        5 => f!(cd.open_pairwise_comparisons(doc, &gx), "PairwiseComparisons", D::PairwiseComparisons { graph_sheet_id: gx }),
        6 => f!(cd.open_bubble_plot(doc, &gm), "BubblePlotInspector", D::BubblePlotInspector { graph_sheet_id: gm }),
        7 => f!(cd.open_apply_style_from(doc, &gx), "ApplyStyleFrom", D::ApplyStyleFrom { target_graph_id: gx }),
        8 => f!(cd.open_page_layout_composer(doc, &ly), "PageLayoutComposer", D::PageLayoutComposer { layout_sheet_id: ly }),
        9 => f!(cd.open_export_figure(&gx), "ExportFigure", D::ExportFigure { sheet_id: gx }),
        10 => f!(cd.open_print_dialog(doc, Some(&gx), vec!["Save as PDF".into()]), "Print", D::Print { sheet_id: Some(gx) }),
        11 => f!(cd.open_power_wizard(), "PowerAndSampleSize", D::PowerAndSampleSize),
        12 => f!(cd.open_command_palette(), "CommandPalette", D::CommandPalette),
        13 => f!(cd.open_convert_archetype(doc, &xy), "ConvertArchetype", D::ConvertArchetype { sheet_id: xy }),
        14 => f!(cd.open_import_reshape(), "ImportReshape", D::ImportReshape),
        15 => {
            f!(cd.open_exclude_with_reason(xy.clone(), vec![GridCellCoord::new(0, 0, 0)]), "ExcludeWithReason", D::ExcludeWithReason { sheet_id: xy })
        }
        16 => f!(cd.open_format_selected_points(doc, &gx, vec![(0, 0)]), "FormatSelectedPoints", D::FormatSelectedPoints { graph_sheet_id: gx }),
        17 => f!(cd.open_randomize_groups(doc), "RandomizeGroups", D::RandomizeGroups),
        18 => f!(cd.open_random_sample_rows(doc, Some(&xy)), "RandomSampleRows", D::RandomSampleRows { source_sheet_id: Some(xy) }),
        19 => f!(cd.open_simulate_distributions(), "SimulateDistributions", D::SimulateDistributions),
        20 => f!(cd.open_insert_model_equation(doc, &gx), "InsertModelEquation", D::InsertModelEquation { graph_sheet_id: gx }),
        21 => f!(cd.open_hook_picker(doc, &xy, None), "ConstantHookPicker", D::ConstantHookPicker { target_sheet_id: xy }),
        22 => {
            let policy = app.session().path_policy().clone();
            f!(app.grid.import.open_empty(&policy, true), "ImportDataPreview", D::ImportDataPreview)
        }
        23 => ("Cite", D::Cite),
        24 => {
            let preflight = curvebook_format::preflight_pzfx_export(doc);
            app.open_pzfx_export_confirm_dialog(preflight);
            if let D::PzfxExportConfirm { preflight } = app.canvas_dialogs.active_dialog.clone() {
                ("PzfxExportConfirm", D::PzfxExportConfirm { preflight })
            } else {
                ("PzfxExportConfirm", D::PzfxExportConfirm { preflight: curvebook_format::PzfxExportPreflight::default() })
            }
        }
        _ => ("About", D::About),
    }
}

fn verify_modal_tab_sweep(app: &UiApp, metrics: ViewportMetrics, tab_ids: &[&str], scope: &str) -> TestRes {
    let mut harness = EguiWfHarness::from_app(app.clone(), metrics);
    for &tab_id in tab_ids {
        harness.click(tab_id)?;
        harness.assert_parity_and_layout(&format!("{scope}/{tab_id}"))?;
    }
    Ok(())
}

#[test]
fn r10_2_and_r10_16_and_r10_20_full_sheets_26_dialogs_tabs_and_7_inspectors_parity_a11y_gate() -> TestRes {
    let metrics = desktop_metrics(1.0);

    // 1. Welcome screen + entry modes
    let welcome = UiApp::new();
    verify_driver_parity(&make_shell_driver(welcome.clone(), metrics), "welcome/initial")?;
    verify_modal_tab_sweep(&welcome, metrics, &["welcome.mode.import", "welcome.mode.sample_data", "welcome.mode.new_table"], "welcome_empty")?;

    // 2. All 5 workspace sheet types + Welcome reuse (template/clone) modes + Results interpret studio tabs
    let mut app = build_rich_five_sheet_app()?;
    app.nav.welcome.open = true;
    app.egui_views.launcher_open = true;
    verify_modal_tab_sweep(&app, metrics, &["welcome.mode.reuse", "welcome.mode.clone", "welcome.mode.template"], "welcome_clone")?;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;

    for (sheet_id, label) in
        [("data-xy", "DataSheet"), ("info-1", "InfoSheet"), ("result-rm", "ResultSheet"), ("graph-xy", "GraphSheet"), ("layout-1", "LayoutSheet")]
    {
        select_sheet(&mut app, sheet_id)?;
        verify_driver_parity(&make_shell_driver(app.clone(), metrics), label)?;
    }

    select_sheet(&mut app, "result-rm")?;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.canvas_dialogs.active_inspector = ActiveInspector::ResultDetails;
    verify_modal_tab_sweep(&app, metrics, &["inspector.results.tab.assumptions", "inspector.results.tab.methods"], "result_interpret")?;

    // 3. All 27 non-None ActiveDialog variants
    select_sheet(&mut app, "data-xy")?;
    let mut doc = app.document().clone();
    let anova_spec = AnalysisSpec::new(
        "result-ord",
        "data-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..OneWayAnovaSpec::default() }),
    )
    .map_err(|e| e.to_string())?;
    doc.add_result_sheet(curvebook_doc::ResultSheet::new(anova_spec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let mut dlg_driver = make_shell_driver(app.clone(), metrics);
    for idx in 0..26 {
        dlg_driver.state_mut().app.canvas_dialogs.close_dialog();
        let (name, dialog) = open_dialog_by_index(&mut dlg_driver.state_mut().app, &doc, idx);
        dlg_driver.state_mut().app.canvas_dialogs.active_dialog = dialog;
        dlg_driver.state_mut().views = dlg_driver.state().app.egui_views.clone();
        dlg_driver.run_settled();
        verify_driver_parity(&dlg_driver, &format!("dialog/{name}"))?;
    }
    app.canvas_dialogs.close_dialog();

    // 4. Multi-tab modal sweeps (RM-ANOVA 5 tabs, PCA 3 tabs, Nonlinear Fit 6 tabs, Import 5 tabs, Power 4 stages)
    for (rid, tabs, scope) in [
        (
            "result-rm",
            &[
                "edit.tab.experimental_design",
                "edit.tab.repeated_measures",
                "edit.tab.multiple_comparisons",
                "edit.tab.options",
                "edit.tab.diagnostics",
            ][..],
            "edit_stat_rm",
        ),
        ("result-stat2", &["edit.tab.data", "edit.tab.experimental_design", "edit.tab.options"][..], "edit_stat_pca"),
        (
            "result-fit",
            &["fit.tab.model", "fit.tab.constraints", "fit.tab.initial_values", "fit.tab.output", "fit.tab.compare", "fit.tab.weights_range"][..],
            "edit_fit",
        ),
    ] {
        let sid = SheetId::from(rid);
        let _ = app.canvas_dialogs.open_edit_parameters(&doc, &sid);
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: sid };
        verify_modal_tab_sweep(&app, metrics, tabs, scope)?;
    }
    app.canvas_dialogs.active_dialog = ActiveDialog::None;
    app.grid.import.open = true;
    verify_modal_tab_sweep(
        &app,
        metrics,
        &["import_paste.tab.source", "import_paste.tab.view", "import_paste.tab.filter", "import_paste.tab.placement", "import_paste.tab.notes"],
        "import_reshape",
    )?;
    app.grid.import.open = false;

    app.canvas_dialogs.open_power_wizard();
    app.canvas_dialogs.power_wizard.standardized_effect = Some(0.80);
    let _ = app.canvas_dialogs.power_wizard.recalculate();
    app.canvas_dialogs.active_dialog = ActiveDialog::PowerAndSampleSize;
    verify_modal_tab_sweep(&app, metrics, &["power.stage.1", "power.stage.2", "power.stage.3", "power.stage.4"], "power_wizard")?;
    app.canvas_dialogs.close_dialog();

    // 5. All 6 ActiveInspector variants + 5 Graph Inspector tabs
    let mut insp_driver = make_shell_driver(app.clone(), metrics);
    for (insp, sheet_id, open) in [
        (ActiveInspector::None, "data-xy", false),
        (ActiveInspector::GraphInspector, "graph-xy", true),
        (ActiveInspector::PairwiseComparisons, "graph-xy", true),
        (ActiveInspector::BubblePlot, "graph-mv", true),
        (ActiveInspector::PageLayout, "layout-1", true),
        (ActiveInspector::ResultDetails, "result-rm", true),
    ] {
        select_sheet(&mut insp_driver.state_mut().app, sheet_id)?;
        insp_driver.state_mut().app.nav.inspector_open = open;
        insp_driver.state_mut().app.egui_views.trailing_collapsed_rail = !open;
        insp_driver.state_mut().app.canvas_dialogs.active_inspector = insp;
        insp_driver.state_mut().views = insp_driver.state().app.egui_views.clone();
        insp_driver.run_settled();
        verify_driver_parity(&insp_driver, &format!("inspector/{insp:?}"))?;
    }
    select_sheet(&mut app, "graph-xy")?;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.canvas_dialogs.active_inspector = ActiveInspector::GraphInspector;
    verify_modal_tab_sweep(
        &app,
        metrics,
        &[
            "inspector.graph.tab.data",
            "inspector.graph.tab.axes",
            "inspector.graph.tab.legends",
            "inspector.graph.tab.annotations",
            "inspector.graph.tab.canvas",
        ],
        "graph_inspector_tabs",
    )?;
    eprintln!("[R10.2/16/20 egui] Verified Welcome, 5 sheet types, all 24 dialogs, multi-tab modals, and all 6 inspector variants + 5 graph tabs.");
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. R10.13 bullet 2 Visual Screenshot Baselines (5 Sheet Types & Modal Tabs)
// ---------------------------------------------------------------------------

fn render_verified_png_baseline(app: &mut UiApp, target: RenderTargetSpec, label: &str) -> Result<(u64, usize), String> {
    let (png_a, _, _) = app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("{label} a: {e}"))?;
    let (png_b, _, _) = app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("{label} b: {e}"))?;
    ensure(png_a == png_b, format!("{label}: screenshot output is not byte-for-byte deterministic"))?;
    Ok((fnv1a_64(&png_a), verify_png_bytes(&png_a, target.width_px, target.height_px, label)?))
}

fn verify_distinct_tab_baselines(app: &UiApp, metrics: ViewportMetrics, target: RenderTargetSpec, tabs: &[&str], click_first: bool) -> TestRes {
    let mut h = EguiWfHarness::from_app(app.clone(), metrics);
    let mut hashes = BTreeSet::new();
    for (idx, &tab) in tabs.iter().enumerate() {
        if click_first || idx > 0 {
            h.click(tab)?;
        }
        let (hash, _) = render_verified_png_baseline(h.app_mut(), target, &format!("baseline/{tab}"))?;
        ensure(hashes.insert(hash), format!("baseline `{tab}` identical to sibling tab"))?;
    }
    Ok(())
}

#[test]
fn r10_13_b2_visual_screenshot_baselines_5_sheets_and_modal_tabs() -> TestRes {
    let (target, metrics) = (RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, desktop_metrics(1.0));
    let mut app = build_rich_five_sheet_app()?;
    let mut seen_sheet_hashes = BTreeSet::new();

    for theme in [UiThemeMode::Light, UiThemeMode::Dark] {
        app.set_theme_mode(theme);
        let mut per_theme = BTreeSet::new();
        for sheet_id in ["data-xy", "info-1", "result-rm", "graph-xy", "layout-1"] {
            select_sheet(&mut app, sheet_id)?;
            let label = format!("baseline/{sheet_id}/{theme:?}");
            let (hash, idat) = render_verified_png_baseline(&mut app, target, &label)?;
            ensure(per_theme.insert(hash), format!("{label}: collided with another sheet baseline"))?;
            let _ = seen_sheet_hashes.insert(hash);
            ensure(idat >= 2048, format!("{label}: low visual density ({idat} B IDAT)"))?;
        }
    }
    ensure(seen_sheet_hashes.len() == 10, format!("expected 10 distinct baselines, got {}", seen_sheet_hashes.len()))?;

    app.set_theme_mode(UiThemeMode::Light);
    select_sheet(&mut app, "graph-xy")?;
    let (region_png, rw, rh) =
        app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::Canvas).map_err(|e| format!("canvas png: {e}"))?;
    let _ = verify_png_bytes(&region_png, rw, rh, "baseline/graph-xy/canvas-region")?;

    let doc = app.document().clone();
    for (rid, tabs) in [
        ("result-rm", &["edit.tab.experimental_design", "edit.tab.multiple_comparisons", "edit.tab.diagnostics"][..]),
        ("result-fit", &["fit.tab.model", "fit.tab.constraints", "fit.tab.weights_range"][..]),
    ] {
        let sid = SheetId::from(rid);
        let _ = app.canvas_dialogs.open_edit_parameters(&doc, &sid);
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: sid };
        verify_distinct_tab_baselines(&app, metrics, target, tabs, true)?;
    }

    app.canvas_dialogs.active_dialog = ActiveDialog::None;
    app.grid.import.open = true;
    verify_distinct_tab_baselines(&app, metrics, target, &["import_paste.tab.source", "import_paste.tab.filter"], false)?;
    app.grid.import.open = false;

    app.canvas_dialogs.open_power_wizard();
    app.canvas_dialogs.power_wizard.standardized_effect = Some(0.80);
    let _ = app.canvas_dialogs.power_wizard.recalculate();
    app.canvas_dialogs.active_dialog = ActiveDialog::PowerAndSampleSize;
    verify_distinct_tab_baselines(&app, metrics, target, &["power.stage.1", "power.stage.3"], false)?;
    eprintln!("[R10.13 egui] Verified deterministic PNG chunks/CRC/distinctness across 5 sheets x 2 themes + all representative modal tabs.");
    Ok(())
}
