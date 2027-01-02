//! Four-category `Preferences` modal (`gui-layout-spec.md` §8.14) and staged keyboard shortcut editor.

use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use egui::{Context, Key, Ui};

use crate::UiApp;
use crate::i18n::{BETA_ACTIVE_LOCALES, is_rtl_locale, locale_display_name, locale_picker_label, normalize_locale, tr};
use crate::modal_predicates::ControlEnablement;
use crate::theme::UiThemeMode;
use crate::workspace_nav::NavigatorNestingMode;

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, SettingsRowSpec, settings_card, settings_row, settings_row_divider, show_scrolled_modal};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, modal_bounds, render_trailing_modal_footer};
use super::preferences_shortcuts::{ShortcutsTabCtx, apply_captured_shortcut, capture_keyboard_combo, render_prefs_shortcuts};
use super::{AppModalsEguiState, PreferencesCategory};

#[derive(Clone, Copy)]
struct PrefsTabCtx<'a> {
    app: &'a UiApp,
    locale: &'a str,
    tokens: &'a Tokens,
}

// ============================================================================
// 2. Four-Category Preferences Modal (§8.14)
// ============================================================================

pub(super) fn render_preferences_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    if state.preferences.staged_shortcuts.is_none() {
        state.preferences.staged_shortcuts = Some(app.shortcuts.clone());
    }
    if state.preferences.initial_snapshot.is_none() {
        state.preferences.capture_live_snapshot(super::PreferencesSnapshot {
            locale: app.locale.clone(),
            theme_mode: app.theme.mode,
            ui_scale: app.theme.ui_scale,
            nesting_mode: app.nav.nesting_mode,
            preview_filter: app.preview_filter,
            compact_toolbar: app.compact_toolbar,
            alt_selects_menu_bar: app.alt_selects_menu_bar,
        });
    }
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "prefs.title");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 720.0);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape) {
        if state.preferences.shortcut_capture_armed {
            state.preferences.shortcut_capture_armed = false;
        } else {
            state.preferences.shortcut_capture_armed = false;
            state.preferences.shortcut_search_focus_requested = false;
            intents.push(UiIntent::ClosePreferences { save: false });
        }
    }

    let enter_guard = crate::egui_shell::ui_kit::ModalEnterGuard::capture(ctx);

    // Typing into a text field (shortcut search, combination box) is text, not a key to bind.
    if state.preferences.shortcut_capture_armed && ctx.text_edit_focused() {
        state.preferences.shortcut_capture_armed = false;
    }

    // Optional live key-capture when armed on Keyboard Shortcuts tab.
    let mut captured_this_frame = false;
    if state.preferences.active_category == PreferencesCategory::KeyboardShortcuts
        && state.preferences.shortcut_capture_armed
        && let Some(combo) = capture_keyboard_combo(ctx)
    {
        apply_captured_shortcut(app, state, combo, locale, intents);
        captured_this_frame = true;
    }

    let footer_h = if inner_w < 460.0 { 68.0 } else { 42.0 };
    let body_max_h = (max_h - 118.0 - footer_h).max(110.0);
    let out = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique("egui_shell_preferences_modal"),
            scroll_id: "app_modal.preferences.scroll",
            widget_id: "dialog.preferences",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h,
            footer_separator: true,
        },
        &mut (&mut *state, &mut *intents),
        |ui, meta, (state, _)| {
            // 4-Category tab/sidebar bar (wraps safely at 640x420 & 1440x600).
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(body_w);
                for &cat in &PreferencesCategory::ALL {
                    let cat_lbl = tr(locale, cat.label_key());
                    let wid = format!("edit.tab.prefs.{}", cat.slug());
                    let selected = state.preferences.active_category == cat;
                    if FormCtx::modal(ui, tokens, meta).modal_tab(&wid, cat_lbl, selected).clicked() {
                        let switched = state.preferences.active_category != cat;
                        state.preferences.active_category = cat;
                        state.preferences.shortcut_capture_armed = false;
                        if cat == PreferencesCategory::KeyboardShortcuts {
                            if switched {
                                state.preferences.shortcut_search_focus_requested = true;
                            }
                        } else {
                            state.preferences.shortcut_search_focus_requested = false;
                        }
                    }
                }
            });
            ui.add_space(tokens.metrics.space_md);
            ui.separator();
            ui.add_space(tokens.metrics.space_xs);
        },
        |ui, meta, (state, intents)| {
            let prefs_ctx = PrefsTabCtx { app, locale, tokens };
            match state.preferences.active_category {
                PreferencesCategory::General => render_prefs_general(ui, app, locale, body_w, tokens, meta, intents),
                PreferencesCategory::Appearance => render_prefs_appearance(ui, prefs_ctx, state, meta, intents),
                PreferencesCategory::Language => render_prefs_language(ui, locale, body_w, tokens, meta, intents),
                PreferencesCategory::KeyboardShortcuts => {
                    render_prefs_shortcuts(ui, ShortcutsTabCtx { app, locale, body_w, body_max_h, tokens }, state, meta, intents)
                }
            }
        },
        |ui, meta, (state, intents)| {
            let cancel_lbl = tr(locale, "btn.cancel");
            let ok_lbl = tr(locale, "btn.ok");
            render_trailing_modal_footer(
                ui,
                meta,
                TrailingModalFooterSpec { body_w, leading_labels: &[], trailing_labels: &[cancel_lbl, ok_lbl], tokens },
                &mut (&mut **state, &mut **intents),
                |_, _, _| {},
                |ui, meta, (state, intents)| {
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.cancel",
                            label: cancel_lbl,
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::FooterSecondary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        state.preferences.shortcut_capture_armed = false;
                        state.preferences.shortcut_search_focus_requested = false;
                        intents.push(UiIntent::ClosePreferences { save: false });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "modal.ok",
                            label: ok_lbl,
                            command_id: None,
                            selected: true,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::Primary,
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        state.preferences.shortcut_capture_armed = false;
                        state.preferences.shortcut_search_focus_requested = false;
                        intents.push(UiIntent::UpdatePreferencesDraft(Box::new(state.preferences.clone())));
                        intents.push(UiIntent::ClosePreferences { save: true });
                    }
                },
            );
        },
    );

    if !captured_this_frame && !state.preferences.shortcut_capture_armed && enter_guard.consume_submit_enter(ctx, true) {
        state.preferences.shortcut_capture_armed = false;
        state.preferences.shortcut_search_focus_requested = false;
        intents.push(UiIntent::UpdatePreferencesDraft(Box::new(state.preferences.clone())));
        intents.push(UiIntent::ClosePreferences { save: true });
    } else if out.backdrop_clicked
        && !state.preferences.shortcut_capture_armed
        && !egui::Popup::is_any_open(ctx)
        && state.preferences.shortcut_combo_draft.is_empty()
        && state.preferences.staged_shortcuts.as_ref().is_none_or(|staged| *staged == app.shortcuts)
        && state.preferences.initial_snapshot.as_ref().is_some_and(|snap| {
            snap.locale == app.locale
                && snap.theme_mode == app.theme.mode
                && (snap.ui_scale - app.theme.ui_scale).abs() <= 1e-4
                && snap.nesting_mode == app.nav.nesting_mode
                && snap.preview_filter == app.preview_filter
                && snap.compact_toolbar == app.compact_toolbar
                && snap.alt_selects_menu_bar == app.alt_selects_menu_bar
        })
    {
        state.preferences.shortcut_capture_armed = false;
        state.preferences.shortcut_search_focus_requested = false;
        intents.push(UiIntent::ClosePreferences { save: false });
    }

    out.capture
}

fn render_prefs_general(
    ui: &mut Ui,
    app: &UiApp,
    locale: &str,
    _body_w: f32,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    settings_card(ui, tokens, Some(tr(locale, "prefs.general.workspace_heading")), |ui| {
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.general.tree_heading"),
                description: Some(tr(locale, "prefs.general.tree_desc")),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                    for (wid, lbl, mode, tip_key) in [
                        (
                            "prefs.general.nav_separate",
                            tr(locale, "prefs.general.nav_separate"),
                            NavigatorNestingMode::SeparateFolders,
                            "tooltip.app.prefs.nav_separate",
                        ),
                        (
                            "prefs.general.nav_nested",
                            tr(locale, "prefs.general.nav_nested"),
                            NavigatorNestingMode::NestedResultsUnderData,
                            "tooltip.app.prefs.nav_nested",
                        ),
                    ] {
                        let selected = app.nav.nesting_mode == mode;
                        if super::helpers::app_button_with_tooltip(
                            ui,
                            meta,
                            AppBtn {
                                widget_id: wid,
                                label: lbl,
                                command_id: None,
                                selected,
                                enabled: true,
                                disabled_reason: None,
                                role: AppBtnRole::Toggle,
                            },
                            tokens,
                            tr(locale, tip_key),
                        )
                        .clicked()
                            && !selected
                        {
                            intents.push(UiIntent::SetNavigatorNesting { mode });
                        }
                    }
                });
            },
        );

        settings_row_divider(ui, tokens);
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.general.menu_bar_access"),
                description: Some(tr(locale, "prefs.general.menu_bar_access_desc")),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                let alt_menu = app.alt_selects_menu_bar;
                if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
                    "prefs.general.alt_selects_menu_bar",
                    tr(locale, "prefs.general.alt_selects_menu_bar"),
                    alt_menu,
                    &ControlEnablement::enabled(),
                    tr(locale, "tooltip.app.prefs.alt_menu"),
                ) {
                    intents.push(UiIntent::SetAltSelectsMenuBar { enabled: !alt_menu });
                }
            },
        );
    });

    ui.add_space(tokens.metrics.space_lg);
    settings_card(ui, tokens, Some(tr(locale, "prefs.language.region_heading")), |ui| {
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.language.regional_preset"),
                description: Some(tr(locale, "prefs.language.regional_preset_desc")),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, _| {
                let norm = normalize_locale(app.locale_preset.locale.as_str());
                let preset_label = format!("{} ({norm})", locale_display_name(norm));
                ui.label(egui::RichText::new(preset_label).color(tokens.text_strong));
            },
        );
    });

    render_prefs_file_associations(ui, locale, tokens, meta, intents, std::env::consts::OS);
}

fn render_prefs_file_associations(
    ui: &mut Ui,
    locale: &str,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    target_os: &str,
) {
    if !matches!(target_os, "macos" | "windows") {
        return;
    }
    let body_key = if target_os == "windows" { "banner.default_handler_external.body_windows" } else { "banner.default_handler_external.body_macos" };
    let body = tr(locale, body_key);
    ui.add_space(tokens.metrics.space_lg);
    settings_card(ui, tokens, Some(tr(locale, "settings.file_associations.heading")), |ui| {
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "settings.file_associations.heading"),
                description: Some(body),
                tooltip: None,
                enabled: true,
                compact: true,
            },
            |ui, meta| {
                if target_os == "windows"
                    && super::helpers::app_button_with_tooltip(
                        ui,
                        meta,
                        AppBtn {
                            widget_id: "prefs.general.open_default_apps",
                            label: tr(locale, "settings.file_associations.open_default_apps"),
                            command_id: None,
                            selected: false,
                            enabled: true,
                            disabled_reason: None,
                            role: AppBtnRole::Ghost,
                        },
                        tokens,
                        body,
                    )
                    .clicked()
                {
                    intents.push(UiIntent::OpenWindowsDefaultApps);
                }
            },
        );
    });
}

fn render_prefs_appearance(
    ui: &mut Ui,
    ctx: PrefsTabCtx<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let PrefsTabCtx { app, locale, tokens } = ctx;
    let scale_pct = (f64::from(app.theme.ui_scale) * 100.0).clamp_or_lo(75.0, 300.0);
    settings_card(ui, tokens, Some(tr(locale, PreferencesCategory::Appearance.label_key())), |ui| {
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.appearance.theme_heading"),
                description: Some(tr(locale, "prefs.appearance.theme_desc")),
                tooltip: Some(tr(locale, "tooltip.app.prefs.theme")),
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                    for (wid, lbl, mode) in [
                        ("prefs.appearance.theme.light", tr(locale, "theme.light"), UiThemeMode::Light),
                        ("prefs.appearance.theme.dark", tr(locale, "theme.dark"), UiThemeMode::Dark),
                        ("prefs.appearance.theme.high_contrast", tr(locale, "prefs.appearance.theme_high_contrast_aaa"), UiThemeMode::HighContrast),
                    ] {
                        let selected = app.theme.mode == mode;
                        if app_button(
                            ui,
                            meta,
                            AppBtn {
                                widget_id: wid,
                                label: lbl,
                                command_id: None,
                                selected,
                                enabled: true,
                                disabled_reason: None,
                                role: AppBtnRole::Toggle,
                            },
                            tokens,
                        )
                        .clicked()
                            && !selected
                        {
                            intents.push(UiIntent::SetTheme(mode));
                        }
                    }
                });
            },
        );

        settings_row_divider(ui, tokens);
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.appearance.ui_scale"),
                description: Some(tr(locale, "prefs.appearance.ui_scale_desc")),
                tooltip: Some(tr(locale, "tooltip.app.prefs.ui_scale")),
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                let scale_lbl = tr(locale, "prefs.appearance.ui_scale");
                let out = ui
                    .allocate_ui_with_layout(
                        egui::vec2(110.0, tokens.metrics.min_hit_target_pt),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let cfg = ScrubUnitFieldConfig {
                                step_per_pt: 2.0,
                                decimals: 0,
                                allow_unit_switch: false,
                                ..ScrubUnitFieldConfig::new("prefs.appearance.ui_scale", "", 75.0, 300.0)
                            };
                            render_scrub_unit_field(ui, scale_pct, &mut state.preferences.ui_scale_spinner, cfg, tokens, meta)
                        },
                    )
                    .inner;
                let a11y_lbl = scale_lbl.to_owned();
                out.response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::SpinButton, true, a11y_lbl.clone()));
                if let Some(entry) = meta.entries.iter_mut().rev().find(|e| e.widget_id == "prefs.appearance.ui_scale") {
                    entry.label = scale_lbl.to_owned();
                }
                if let Some(pct) = out.committed_value {
                    let clamped = (pct / 100.0).clamp_or_lo(0.75, 3.0) as f32;
                    intents.push(UiIntent::SetUiScale(clamped));
                }
            },
        );

        settings_row_divider(ui, tokens);
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.appearance.cvd_heading"),
                description: Some(tr(locale, "prefs.appearance.cvd_desc")),
                tooltip: Some(tr(locale, "tooltip.app.prefs.cvd")),
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                    for (wid, lbl, filter) in [
                        ("prefs.appearance.cvd.normal", tr(locale, "inspector.cvd.normal"), CanvasPreviewFilter::Normal),
                        ("prefs.appearance.cvd.protanopia", tr(locale, "status.preview_filter.item.protanopia"), CanvasPreviewFilter::Protanopia),
                        (
                            "prefs.appearance.cvd.deuteranopia",
                            tr(locale, "status.preview_filter.item.deuteranopia"),
                            CanvasPreviewFilter::Deuteranopia,
                        ),
                        ("prefs.appearance.cvd.tritanopia", tr(locale, "status.preview_filter.item.tritanopia"), CanvasPreviewFilter::Tritanopia),
                        ("prefs.appearance.cvd.grayscale", tr(locale, "inspector.cvd.grayscale"), CanvasPreviewFilter::GrayscalePrint),
                    ] {
                        let selected = app.preview_filter == filter;
                        if app_button(
                            ui,
                            meta,
                            AppBtn {
                                widget_id: wid,
                                label: lbl,
                                command_id: Some("ui.previewFilter.set"),
                                selected,
                                enabled: true,
                                disabled_reason: None,
                                role: AppBtnRole::Toggle,
                            },
                            tokens,
                        )
                        .clicked()
                            && !selected
                        {
                            intents.push(UiIntent::SetPreviewFilter { filter });
                        }
                    }
                });
            },
        );

        settings_row_divider(ui, tokens);
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.appearance.compact_toolbar"),
                description: Some(tr(locale, "prefs.appearance.compact_toolbar_desc")),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                let compact = app.compact_toolbar;
                if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
                    "prefs.appearance.compact_toolbar",
                    tr(locale, "prefs.appearance.compact_toolbar_checkbox"),
                    compact,
                    &ControlEnablement::enabled(),
                    tr(locale, "tooltip.app.prefs.compact_toolbar"),
                ) {
                    intents.push(UiIntent::SetCompactToolbar { compact: !compact });
                }
            },
        );
    });

    ui.add_space(tokens.metrics.space_lg);
    let font_book_summary = tr(locale, "prefs.appearance.font_book_summary").replace("{scale}", &format!("{scale_pct:.0}"));
    ui.label(egui::RichText::new(font_book_summary).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
}

fn render_prefs_language(ui: &mut Ui, locale: &str, body_w: f32, tokens: &Tokens, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    settings_card(ui, tokens, Some(tr(locale, "prefs.language.heading")), |ui| {
        ui.add(
            egui::Label::new(
                egui::RichText::new(tr(locale, "prefs.language.subtitle")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted),
            )
            .wrap(),
        );
        ui.add_space(tokens.metrics.space_md);

        ui.horizontal_wrapped(|ui| {
            ui.set_max_width((body_w - tokens.metrics.space_xl * 2.0).max(160.0));
            for &code in BETA_ACTIVE_LOCALES {
                if is_rtl_locale(code) {
                    continue;
                }
                let display = locale_picker_label(code);
                let selected = locale == code;
                if app_button(
                    ui,
                    meta,
                    AppBtn {
                        widget_id: &format!("prefs.locale.{code}"),
                        label: &display,
                        command_id: None,
                        selected,
                        enabled: true,
                        disabled_reason: None,
                        role: AppBtnRole::Toggle,
                    },
                    tokens,
                )
                .clicked()
                    && !selected
                {
                    intents.push(UiIntent::SetLocale(code.to_owned()));
                }
            }
        });

        ui.add_space(tokens.metrics.space_sm);
        ui.add(
            egui::Label::new(
                egui::RichText::new(tr(locale, "prefs.language.machine_translated_note"))
                    .size(tokens.metrics.font_ui_small_pt)
                    .color(tokens.text_muted),
            )
            .wrap(),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capturing_enter_shortcut_does_not_save_and_close_preferences_same_frame() {
        let app = UiApp::new();
        let ctx = Context::default();
        let tokens = Tokens::default();
        let mut state = AppModalsEguiState::default();
        state.preferences.active_category = PreferencesCategory::KeyboardShortcuts;
        state.preferences.shortcut_capture_armed = true;

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
            events: vec![egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut intents);
        });
        out.textures_delta.clear();

        assert!(!state.preferences.shortcut_capture_armed);
        assert_eq!(state.preferences.shortcut_combo_draft, "Enter");
        assert!(
            !intents.intents().iter().any(|i| matches!(i, UiIntent::ClosePreferences { .. })),
            "capturing Enter must not close Preferences on the same frame"
        );
    }

    #[test]
    fn enter_in_preferences_search_textbox_does_not_submit_modal() {
        let app = UiApp::new();
        let ctx = Context::default();
        let tokens = Tokens::default();
        let mut state = AppModalsEguiState::default();
        state.preferences.active_category = PreferencesCategory::KeyboardShortcuts;

        let raw0 = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() };
        let mut meta0 = FrameInspectMeta::default();
        let mut out0 = ctx.run_ui(raw0, |ui| {
            let _ = render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta0, &mut PendingUiIntents::default());
        });
        out0.textures_delta.clear();

        let search_id = meta0.entries.iter().find(|e| e.widget_id == "prefs.shortcuts.search").expect("search box").egui_id;
        ctx.memory_mut(|m| m.request_focus(search_id));

        let mut out1 = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() },
            |ui| {
                let _ =
                    render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
            },
        );
        out1.textures_delta.clear();

        let mut intents = PendingUiIntents::default();
        let mut out2 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
                events: vec![egui::Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                let _ = render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut intents);
            },
        );
        out2.textures_delta.clear();

        assert!(
            !intents.intents().iter().any(|i| matches!(i, UiIntent::ClosePreferences { save: true })),
            "pressing Enter inside Preferences search textbox must not submit and close Preferences"
        );
    }

    #[test]
    fn settings_file_associations_row_renders_across_themes_and_exposes_windows_button() {
        for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
            let theme = crate::theme::UiThemeSpec::for_mode(mode);
            let tokens = Tokens::from_theme_spec(&theme, "en");
            let ctx = egui::Context::default();
            ctx.enable_accesskit();

            let mut win_meta = FrameInspectMeta::default();
            let mut win_out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 480.0))), ..Default::default() },
                |ui| {
                    render_prefs_file_associations(ui, "en", &tokens, &mut win_meta, &mut PendingUiIntents::default(), "windows");
                },
            );
            win_out.textures_delta.clear();
            let btn = win_meta.find_by_widget_id("prefs.general.open_default_apps").expect("Windows Default Apps button");
            let ak = win_out.platform_output.accesskit_update.as_ref().expect("accesskit update");
            let (_, node) = ak.nodes.iter().find(|(id, _)| *id == btn.accesskit_id).expect("AccessKit node for Windows Default Apps button");
            assert_eq!(node.role(), egui::accesskit::Role::Button, "mode={mode:?}");

            // macOS renders prose row without Windows button; Linux omits the row completely.
            let mut mac_meta = FrameInspectMeta::default();
            let mut mac_out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 480.0))), ..Default::default() },
                |ui| {
                    render_prefs_file_associations(ui, "en", &tokens, &mut mac_meta, &mut PendingUiIntents::default(), "macos");
                },
            );
            mac_out.textures_delta.clear();
            assert!(mac_meta.find_by_widget_id("prefs.general.open_default_apps").is_none());

            let mut linux_meta = FrameInspectMeta::default();
            let mut linux_out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 480.0))), ..Default::default() },
                |ui| {
                    render_prefs_file_associations(ui, "en", &tokens, &mut linux_meta, &mut PendingUiIntents::default(), "linux");
                },
            );
            linux_out.textures_delta.clear();
            assert!(linux_meta.entries.is_empty());
        }
    }

    #[test]
    fn preferences_shortcuts_search_auto_focuses_on_open_and_tab_switch() {
        let app = UiApp::new();
        let ctx = Context::default();
        let tokens = Tokens::default();
        let mut state = AppModalsEguiState::default();
        let raw_plain =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() };

        // 1. Opening directly to KeyboardShortcuts focuses prefs.shortcuts.search.
        state.open_preferences(&app.shortcuts, Some(PreferencesCategory::KeyboardShortcuts));
        assert!(state.preferences.shortcut_search_focus_requested);
        let mut meta0 = FrameInspectMeta::default();
        let mut intents0 = PendingUiIntents::default();
        let mut out0 = ctx.run_ui(raw_plain(), |ui| {
            let _ = render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta0, &mut intents0);
        });
        out0.textures_delta.clear();
        let search_id = meta0.entries.iter().find(|e| e.widget_id == "prefs.shortcuts.search").expect("shortcuts search input").egui_id;
        assert_eq!(ctx.memory(|m| m.focused()), Some(search_id), "prefs.shortcuts.search must auto-focus on direct open");
        assert!(!state.preferences.shortcut_search_focus_requested, "focus flag must clear after non-discarded pass");
        assert!(intents0.intents().is_empty(), "auto-focusing prefs.shortcuts.search must emit zero mutations");

        // 2. Reopening with category=None while remembered category is KeyboardShortcuts also focuses prefs.shortcuts.search.
        ctx.memory_mut(|m| m.surrender_focus(search_id));
        state.close_all();
        assert!(!state.preferences.shortcut_search_focus_requested);
        state.open_preferences(&app.shortcuts, None);
        assert_eq!(state.preferences.active_category, PreferencesCategory::KeyboardShortcuts);
        assert!(state.preferences.shortcut_search_focus_requested);
        let mut out1 = ctx.run_ui(raw_plain(), |ui| {
            let _ = render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
        });
        out1.textures_delta.clear();
        assert_eq!(ctx.memory(|m| m.focused()), Some(search_id), "prefs.shortcuts.search must auto-focus on remembered-tab reopen");
        assert!(!state.preferences.shortcut_search_focus_requested);

        // 3. Opening on General does NOT set shortcut_search_focus_requested, and switching to KeyboardShortcuts tab focuses it.
        ctx.memory_mut(|m| m.surrender_focus(search_id));
        state.close_all();
        state.open_preferences(&app.shortcuts, Some(PreferencesCategory::General));
        assert!(!state.preferences.shortcut_search_focus_requested);
        let mut meta2 = FrameInspectMeta::default();
        let mut out2 = ctx.run_ui(raw_plain(), |ui| {
            let _ = render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta2, &mut PendingUiIntents::default());
        });
        out2.textures_delta.clear();
        let tab_rect =
            meta2.entries.iter().find(|e| e.widget_id == "edit.tab.prefs.keyboard_shortcuts").expect("Keyboard Shortcuts tab").clipped_rect;
        let click_pos = tab_rect.center();

        let mut click_intents = PendingUiIntents::default();
        let mut out_press = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ui| {
                let _ = render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut click_intents);
            },
        );
        out_press.textures_delta.clear();

        let mut meta3 = FrameInspectMeta::default();
        let mut out_release = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ui| {
                let _ = render_preferences_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta3, &mut click_intents);
            },
        );
        out_release.textures_delta.clear();
        assert_eq!(state.preferences.active_category, PreferencesCategory::KeyboardShortcuts);
        let search_id_after_tab =
            meta3.entries.iter().find(|e| e.widget_id == "prefs.shortcuts.search").expect("shortcuts search after tab switch").egui_id;
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(search_id_after_tab),
            "switching to Keyboard Shortcuts tab must auto-focus prefs.shortcuts.search"
        );
        assert!(!state.preferences.shortcut_search_focus_requested);
        assert!(click_intents.intents().is_empty(), "switching to Keyboard Shortcuts tab must emit zero spec mutations");
    }
}
