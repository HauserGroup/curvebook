//! Four-category `Preferences` modal (`gui-layout-spec.md` §8.14) and staged keyboard shortcut editor.

use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use egui::scroll_area::ScrollBarVisibility;
use egui::{Context, Key, Ui};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{BETA_ACTIVE_LOCALES, is_draft_translation_locale, is_rtl_locale, locale_display_name, locale_picker_label, normalize_locale, tr};
use crate::menus::shortcuts::{ShortcutBinding, ShortcutRegistry, normalize_shortcut_combo};
use crate::modal_predicates::ControlEnablement;
use crate::theme::UiThemeMode;
use crate::workspace_nav::NavigatorNestingMode;

use super::super::form_ctx::FormCtx;
use super::super::inspect_bridge::ModalCaptureReport;
use super::super::ui_kit::{ScrolledModalCfg, SettingsRowSpec, settings_card, settings_row, settings_row_divider, show_scrolled_modal};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{AppBtn, app_button, modal_bounds, render_trailing_modal_footer};
use super::{AppModalsEguiState, PreferencesCategory};

#[derive(Clone, Copy)]
struct PrefsTabCtx<'a> {
    app: &'a UiApp,
    locale: &'a str,
    body_w: f32,
    tokens: &'a Tokens,
}

#[derive(Clone, Copy)]
struct ShortcutEditorSpec<'a> {
    active_shortcuts: &'a ShortcutRegistry,
    cmd_id: &'a str,
    binding_opt: Option<&'a ShortcutBinding>,
    body_w: f32,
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
            intents.push(UiIntent::ClosePreferences { save: false });
        }
    }

    let wants_kb_before = ctx.egui_wants_keyboard_input();

    // Optional live key-capture when armed on Keyboard Shortcuts tab.
    let mut captured_this_frame = false;
    if state.preferences.active_category == PreferencesCategory::KeyboardShortcuts
        && state.preferences.shortcut_capture_armed
        && let Some(combo) = capture_keyboard_combo(ctx)
    {
        state.preferences.shortcut_combo_draft = combo;
        state.preferences.shortcut_capture_armed = false;
        state.preferences.shortcut_conflict_error = None;
        captured_this_frame = true;
    }

    let footer_h = if inner_w < 460.0 { 68.0 } else { 42.0 };
    let capture = show_scrolled_modal(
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
            body_max_h: (max_h - 118.0 - footer_h).max(110.0),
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
                        state.preferences.active_category = cat;
                        state.preferences.shortcut_capture_armed = false;
                    }
                }
            });
            ui.add_space(tokens.metrics.space_md);
            ui.separator();
            ui.add_space(tokens.metrics.space_sm);
        },
        |ui, meta, (state, intents)| {
            let prefs_ctx = PrefsTabCtx { app, locale, body_w, tokens };
            match state.preferences.active_category {
                PreferencesCategory::General => render_prefs_general(ui, app, locale, body_w, tokens, meta, intents),
                PreferencesCategory::Appearance => render_prefs_appearance(ui, prefs_ctx, state, meta, intents),
                PreferencesCategory::Language => render_prefs_language(ui, locale, body_w, state, tokens, meta, intents),
                PreferencesCategory::KeyboardShortcuts => render_prefs_shortcuts(ui, prefs_ctx, state, meta, intents),
            }
        },
        |ui, meta, (state, intents)| {
            let cancel_lbl = tr(locale, "btn.cancel");
            let ok_lbl = tr(locale, "btn.ok");
            render_trailing_modal_footer(
                ui,
                meta,
                body_w,
                &[],
                &[cancel_lbl, ok_lbl],
                tokens,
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
                        },
                        tokens,
                    )
                    .clicked()
                    {
                        state.preferences.shortcut_capture_armed = false;
                        intents.push(UiIntent::ClosePreferences { save: false });
                    }
                    if app_button(
                        ui,
                        meta,
                        AppBtn { widget_id: "modal.ok", label: ok_lbl, command_id: None, selected: true, enabled: true, disabled_reason: None },
                        tokens,
                    )
                    .clicked()
                    {
                        state.preferences.shortcut_capture_armed = false;
                        intents.push(UiIntent::UpdatePreferencesDraft(Box::new(state.preferences.clone())));
                        intents.push(UiIntent::ClosePreferences { save: true });
                    }
                },
            );
        },
    );

    if !wants_kb_before
        && !captured_this_frame
        && !state.preferences.shortcut_capture_armed
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Enter)
    {
        state.preferences.shortcut_capture_armed = false;
        intents.push(UiIntent::UpdatePreferencesDraft(Box::new(state.preferences.clone())));
        intents.push(UiIntent::ClosePreferences { save: true });
    }

    capture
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
                        if {
                            let _btn = AppBtn { widget_id: wid, label: lbl, command_id: None, selected, enabled: true, disabled_reason: None };
                            let (_lbl, _en) = (_btn.label, _btn.enabled);
                            let _resp = app_button(ui, meta, _btn, tokens);
                            FormCtx::modal(ui, tokens, meta).attach_button_tooltip(_resp, _lbl, _en, tr(locale, tip_key))
                        }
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
}

fn render_prefs_appearance(
    ui: &mut Ui,
    ctx: PrefsTabCtx<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let PrefsTabCtx { app, locale, body_w: _, tokens } = ctx;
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
                            AppBtn { widget_id: wid, label: lbl, command_id: None, selected, enabled: true, disabled_reason: None },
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

fn render_prefs_language(
    ui: &mut Ui,
    locale: &str,
    body_w: f32,
    state: &mut AppModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    settings_card(ui, tokens, Some(tr(locale, "prefs.language.heading")), |ui| {
        ui.add(
            egui::Label::new(
                egui::RichText::new(tr(locale, "prefs.language.subtitle")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted),
            )
            .wrap(),
        );
        ui.add_space(tokens.metrics.space_md);

        let en_display = locale_picker_label("en");
        let en_selected = locale == "en";
        if app_button(
            ui,
            meta,
            AppBtn {
                widget_id: "prefs.locale.en",
                label: &en_display,
                command_id: None,
                selected: en_selected,
                enabled: true,
                disabled_reason: None,
            },
            tokens,
        )
        .clicked()
            && !en_selected
        {
            intents.push(UiIntent::SetLocale(String::from("en")));
        }

        ui.add_space(tokens.metrics.space_md);
        let draft_open = state.preferences.draft_languages_open.unwrap_or_else(|| is_draft_translation_locale(locale));
        let draft_label = tr(locale, "prefs.language.draft_languages");
        let draft_note = tr(locale, "prefs.language.draft_languages_note");
        if FormCtx::modal(ui, tokens, meta).modal_disclosure_with_tooltip("prefs.language.draft_toggle", draft_label, draft_open, 0, draft_note) {
            state.preferences.draft_languages_open = Some(!draft_open);
        }

        if draft_open {
            ui.add_space(tokens.metrics.space_xs);
            ui.add(egui::Label::new(egui::RichText::new(draft_note).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted)).wrap());
            ui.add_space(tokens.metrics.space_sm);

            // Display the 14 non-RTL draft locales (`BETA_ACTIVE_LOCALES` excluding `"en"`).
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width((body_w - tokens.metrics.space_xl * 2.0).max(160.0));
                for &code in BETA_ACTIVE_LOCALES.iter().skip(1) {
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
        }
    });
}

fn render_prefs_shortcuts(
    ui: &mut Ui,
    ctx: PrefsTabCtx<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let PrefsTabCtx { app, locale, body_w, tokens } = ctx;
    let active_shortcuts = state.preferences.effective_shortcuts(&app.shortcuts).clone();

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(body_w);
        ui.label(tr(locale, "prefs.shortcuts.filter"));
        let search_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.preferences.shortcut_search).desired_width(180.0))
        });
        FormCtx::modal(ui, tokens, meta).record_input(
            &search_resp,
            "prefs.shortcuts.search",
            tr(locale, "prefs.shortcuts.search_placeholder"),
            &state.preferences.shortcut_search,
            true,
        );

        let ui_only_lbl = tr(locale, "prefs.shortcuts.ui_only");
        if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
            "prefs.shortcuts.ui_only",
            ui_only_lbl,
            state.preferences.shortcuts_ui_only,
            &ControlEnablement::enabled(),
            tr(locale, "tooltip.app.prefs.shortcut_ui_only"),
        ) {
            state.preferences.shortcuts_ui_only = !state.preferences.shortcuts_ui_only;
        }

        if {
            let _btn = AppBtn {
                widget_id: "prefs.shortcuts.reset_all",
                label: tr(locale, "prefs.shortcuts.reset_all"),
                command_id: None,
                selected: false,
                enabled: true,
                disabled_reason: None,
            };
            let (_lbl, _en) = (_btn.label, _btn.enabled);
            let _resp = app_button(ui, meta, _btn, tokens);
            FormCtx::modal(ui, tokens, meta).attach_button_tooltip(_resp, _lbl, _en, tr(locale, "tooltip.app.prefs.shortcut_reset_all"))
        }
        .clicked()
        {
            state.preferences.shortcut_conflict_error = None;
            if let Some(sel_id) = state.preferences.selected_shortcut_command.as_deref()
                && let Some(binding) = active_shortcuts.get(sel_id)
            {
                state.preferences.shortcut_combo_draft = binding.default_combo.clone();
            }
            intents.push(UiIntent::ResetShortcutBinding { command_id: None });
        }
    });

    ui.add_space(tokens.metrics.space_lg);
    // Selected command editor + pure-Rust conflict check against the staged shortcut snapshot.
    if let Some(sel_id) = state.preferences.selected_shortcut_command.clone() {
        let binding_opt = active_shortcuts.get(&sel_id);
        render_shortcut_editor_bar(
            ui,
            ShortcutEditorSpec { active_shortcuts: &active_shortcuts, cmd_id: &sel_id, binding_opt, body_w, tokens },
            state,
            meta,
            intents,
        );
        ui.add_space(6.0);
    } else {
        ui.label(egui::RichText::new(tr(locale, "prefs.shortcuts.select_hint")).color(tokens.text_muted));
    }

    if let Some(err) = &state.preferences.shortcut_conflict_error {
        let err_resp = ui.add(egui::Label::new(egui::RichText::new(err).color(tokens.link_red).strong()).wrap());
        FormCtx::modal(ui, tokens, meta).record_text(&err_resp, "prefs.shortcuts.conflict", err);
        ui.add_space(4.0);
    }

    ui.separator();
    let needle = state.preferences.shortcut_search.trim().to_lowercase();
    let matching: Vec<(&ShortcutBinding, String, String)> = active_shortcuts
        .bindings()
        .filter_map(|binding| {
            if state.preferences.shortcuts_ui_only && !binding.is_ui {
                return None;
            }
            let localized_label = crate::i18n::command_label(locale, &binding.command_id, &binding.label).to_owned();
            let display_combo =
                if binding.active_combo.is_empty() { String::new() } else { crate::menus::format_shortcut_for_platform(&binding.active_combo) };
            if !needle.is_empty()
                && !binding.command_id.to_lowercase().contains(&needle)
                && !binding.label.to_lowercase().contains(&needle)
                && !localized_label.to_lowercase().contains(&needle)
                && !binding.active_combo.to_lowercase().contains(&needle)
                && !display_combo.to_lowercase().contains(&needle)
            {
                return None;
            }
            Some((binding, localized_label, display_combo))
        })
        .collect();

    let row_h = 24.0_f32;
    let list_w = (body_w - 22.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("prefs.shortcuts.list")
        .max_height(150.0)
        .auto_shrink([false, true])
        .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
        .show_rows(ui, row_h, matching.len(), |ui, row_range| {
            ui.set_width(list_w);
            ui.set_max_width(list_w);
            for idx in row_range {
                let Some((binding, localized_label, display_combo)) = matching.get(idx) else {
                    continue;
                };
                let selected = state.preferences.selected_shortcut_command.as_deref() == Some(binding.command_id.as_str());
                let combo_txt = if display_combo.is_empty() { "(Unbound)" } else { display_combo.as_str() };
                let custom_tag = if binding.is_customized() { " *" } else { "" };
                let row_lbl = format!("{localized_label} [{}] — {combo_txt}{custom_tag}", binding.command_id);
                let btn = crate::egui_shell::ui_kit::egui_button(
                    ui,
                    egui::RichText::new(&row_lbl).small(),
                    crate::egui_shell::ui_kit::ButtonRole::Toggle,
                    selected,
                );
                let resp = ui.add_sized([list_w, 22.0], btn);
                FormCtx::modal(ui, tokens, meta).record_if_visible(
                    &resp,
                    crate::egui_shell::FrameInspectEntryInput::new(&format!("prefs.shortcuts.row.{}", binding.command_id), "option", &row_lbl)
                        .command_id(Some(binding.command_id.as_str()))
                        .value(Some(json!({ "combo": binding.active_combo, "is_ui": binding.is_ui, "selected": selected }))),
                );
                if resp.clicked() {
                    state.preferences.selected_shortcut_command = Some(binding.command_id.clone());
                    state.preferences.shortcut_combo_draft = binding.active_combo.clone();
                    state.preferences.shortcut_conflict_error = None;
                    state.preferences.shortcut_capture_armed = false;
                }
            }
        });
}

fn render_shortcut_editor_bar(
    ui: &mut Ui,
    spec: ShortcutEditorSpec<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ShortcutEditorSpec { active_shortcuts, cmd_id, binding_opt, body_w, tokens } = spec;
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(body_w);
        let editing_lbl = tr(tokens.locale, "prefs.shortcuts.editing").replace("{command}", cmd_id);
        ui.label(egui::RichText::new(editing_lbl).strong());
        let combo_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.preferences.shortcut_combo_draft).desired_width(140.0))
        });
        FormCtx::modal(ui, tokens, meta).record_input(
            &combo_resp,
            "prefs.shortcuts.combo_input",
            tr(tokens.locale, "prefs.shortcuts.key_combo"),
            &state.preferences.shortcut_combo_draft,
            true,
        );

        let cap_lbl = if state.preferences.shortcut_capture_armed {
            tr(tokens.locale, "prefs.shortcuts.listening")
        } else {
            tr(tokens.locale, "prefs.shortcuts.capture_keys")
        };
        if {
            let _btn = AppBtn {
                widget_id: "prefs.shortcuts.capture",
                label: cap_lbl,
                command_id: None,
                selected: state.preferences.shortcut_capture_armed,
                enabled: true,
                disabled_reason: None,
            };
            let (_lbl, _en) = (_btn.label, _btn.enabled);
            let _resp = app_button(ui, meta, _btn, tokens);
            FormCtx::modal(ui, tokens, meta).attach_button_tooltip(_resp, _lbl, _en, tr(tokens.locale, "tooltip.app.prefs.shortcut_capture"))
        }
        .clicked()
        {
            state.preferences.shortcut_capture_armed = !state.preferences.shortcut_capture_armed;
        }

        if app_button(
            ui,
            meta,
            AppBtn {
                widget_id: "prefs.shortcuts.apply",
                label: tr(tokens.locale, "prefs.shortcuts.apply"),
                command_id: None,
                selected: true,
                enabled: true,
                disabled_reason: None,
            },
            tokens,
        )
        .clicked()
        {
            validate_and_queue_shortcut(active_shortcuts, state, cmd_id, binding_opt, tokens.locale, intents);
        }

        if app_button(
            ui,
            meta,
            AppBtn {
                widget_id: "prefs.shortcuts.reset_one",
                label: tr(tokens.locale, "btn.reset"),
                command_id: None,
                selected: false,
                enabled: true,
                disabled_reason: None,
            },
            tokens,
        )
        .clicked()
        {
            state.preferences.shortcut_conflict_error = None;
            if let Some(b) = binding_opt {
                state.preferences.shortcut_combo_draft = b.default_combo.clone();
            }
            intents.push(UiIntent::ResetShortcutBinding { command_id: Some(cmd_id.to_owned()) });
        }
    });
}

fn validate_and_queue_shortcut(
    active_shortcuts: &ShortcutRegistry,
    state: &mut AppModalsEguiState,
    cmd_id: &str,
    binding_opt: Option<&ShortcutBinding>,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    match normalize_shortcut_combo(&state.preferences.shortcut_combo_draft) {
        Err(syntax_err) => {
            state.preferences.shortcut_conflict_error = Some(syntax_err);
        }
        Ok(normalized) => {
            let scope = binding_opt.map(|b| b.scope);
            let conflict = match scope {
                Some(sc) => active_shortcuts.find_conflict_with_scope(&normalized, sc, Some(cmd_id)),
                None => active_shortcuts.find_conflict(&normalized, Some(cmd_id)),
            };
            if let Some(other_cmd) = conflict {
                let msg = tr(locale, "prefs.shortcuts.conflict").replace("{combo}", &normalized).replace("{command}", other_cmd);
                state.preferences.shortcut_conflict_error = Some(msg);
            } else {
                state.preferences.shortcut_conflict_error = None;
                state.preferences.shortcut_combo_draft = normalized.clone();
                intents.push(UiIntent::SetShortcutBinding { command_id: cmd_id.into(), combo: normalized });
            }
        }
    }
}

fn capture_keyboard_combo(ctx: &Context) -> Option<String> {
    let captured = ctx.input(|input| {
        for ev in &input.events {
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                if *key == Key::Escape && modifiers.is_none() {
                    return None;
                }
                if let Some(key_name) = crate::egui_shell::inspect_bridge::map_egui_key_to_shortcut_name(*key) {
                    let mut parts = Vec::new();
                    if modifiers.mac_cmd || (modifiers.command && !modifiers.ctrl) {
                        parts.push("Cmd");
                    }
                    if modifiers.ctrl {
                        parts.push("Ctrl");
                    }
                    if modifiers.alt {
                        parts.push("Alt");
                    }
                    if modifiers.shift {
                        parts.push("Shift");
                    }
                    parts.push(key_name);
                    return Some((*modifiers, *key, parts.join("+")));
                }
            }
        }
        None
    });
    if let Some((modifiers, key, combo)) = captured {
        let _ = crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, modifiers, key);
        Some(combo)
    } else {
        None
    }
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
}
