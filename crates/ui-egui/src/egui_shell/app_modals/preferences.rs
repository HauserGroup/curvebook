//! Four-category `Preferences` modal (`gui-layout-spec.md` §8.14) and staged keyboard shortcut editor.

use curvebook_math::SafeClamp;
use curvebook_palette::CanvasPreviewFilter;
use egui::scroll_area::ScrollBarVisibility;
use egui::{Context, Key, Ui};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{BETA_ACTIVE_LOCALES, is_rtl_locale, locale_picker_label, normalize_locale, tr};
use crate::menus::shortcuts::{ShortcutBinding, ShortcutRegistry, normalize_shortcut_combo};
use crate::theme::UiThemeMode;
use crate::workspace_nav::NavigatorNestingMode;

use super::super::form_ctx::FormCtx;
use super::super::ui_kit::{ScrolledModalCfg, SettingsRowSpec, settings_card, settings_row, settings_row_divider, show_scrolled_modal};
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::helpers::{AppBtn, app_button, modal_bounds, render_trailing_modal_footer, report_from_capture};
use super::{AppModalFrameReport, AppModalsEguiState, PreferencesCategory};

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
) -> AppModalFrameReport {
    if state.preferences.staged_shortcuts.is_none() {
        state.preferences.staged_shortcuts = Some(app.shortcuts.clone());
    }
    if state.preferences.initial_snapshot.is_none() {
        state.preferences.capture_live_snapshot(
            &app.locale,
            app.theme.mode,
            app.theme.ui_scale,
            app.nav.nesting_mode,
            app.preview_filter,
            app.compact_toolbar,
        );
    }
    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "prefs.title");
    let (inner_w, max_h, body_w) = modal_bounds(ctx, 720.0);

    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
        if state.preferences.shortcut_capture_armed {
            state.preferences.shortcut_capture_armed = false;
        } else {
            state.preferences.shortcut_capture_armed = false;
            intents.push(UiIntent::ClosePreferences { save: false });
        }
    }

    // Optional live key-capture when armed on Keyboard Shortcuts tab.
    if state.preferences.active_category == PreferencesCategory::KeyboardShortcuts
        && state.preferences.shortcut_capture_armed
        && let Some(combo) = capture_keyboard_combo(ctx)
    {
        state.preferences.shortcut_combo_draft = combo;
        state.preferences.shortcut_capture_armed = false;
        state.preferences.shortcut_conflict_error = None;
    }

    let footer_h = if inner_w < 460.0 { 68.0 } else { 42.0 };
    let wants_kb_before = ctx.egui_wants_keyboard_input();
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
                PreferencesCategory::Language => render_prefs_language(ui, locale, body_w, tokens, meta, intents),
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

    if !state.preferences.shortcut_capture_armed
        && !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))
    {
        state.preferences.shortcut_capture_armed = false;
        intents.push(UiIntent::UpdatePreferencesDraft(Box::new(state.preferences.clone())));
        intents.push(UiIntent::ClosePreferences { save: true });
    }

    report_from_capture(capture)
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
    settings_card(ui, tokens, Some(tr(locale, "prefs.general.tree_heading")), |ui| {
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.general.tree_heading"),
                description: Some("Choose whether results appear in their own folder or nested beneath their source data table."),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                ui.horizontal_wrapped(|ui| {
                    for (wid, lbl, mode) in [
                        ("prefs.general.nav_separate", "5-Folder Project Tree", NavigatorNestingMode::SeparateFolders),
                        ("prefs.general.nav_nested", "Nested Data + Results", NavigatorNestingMode::NestedResultsUnderData),
                    ] {
                        let selected = app.nav.nesting_mode == mode;
                        if app_button(
                            ui,
                            meta,
                            AppBtn { widget_id: wid, label: lbl, command_id: None, selected, enabled: true, disabled_reason: None },
                            tokens,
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
                title: "Regional format preset",
                description: Some("Number and decimal formatting follows the active language preset."),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, _| {
                ui.label(egui::RichText::new(app.locale_preset.locale.as_str()).color(tokens.text_strong));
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
    settings_card(ui, tokens, Some(tr(locale, "prefs.appearance.theme_heading")), |ui| {
        settings_row(
            ui,
            tokens,
            meta,
            SettingsRowSpec {
                title: tr(locale, "prefs.appearance.theme_heading"),
                description: Some("Switch between Light, Dark, and High Contrast (AAA) desktop surfaces. Figures always keep white paper."),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                ui.horizontal_wrapped(|ui| {
                    for (wid, lbl, mode) in [
                        ("prefs.appearance.theme.light", "Light", UiThemeMode::Light),
                        ("prefs.appearance.theme.dark", "Dark", UiThemeMode::Dark),
                        ("prefs.appearance.theme.high_contrast", "High Contrast (AAA)", UiThemeMode::HighContrast),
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
                description: Some("Scale desktop chrome and control text between 75% and 300%."),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                let cfg = ScrubUnitFieldConfig {
                    step_per_pt: 2.0,
                    decimals: 0,
                    allow_unit_switch: false,
                    ..ScrubUnitFieldConfig::new("prefs.appearance.ui_scale", tr(locale, "prefs.appearance.ui_scale"), 75.0, 300.0)
                };
                let out = render_scrub_unit_field(ui, scale_pct, &mut state.preferences.ui_scale_spinner, cfg, tokens, meta);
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
                title: "Color-Vision Deficiency & Grayscale Preview (CVD)",
                description: Some("Simulate color-vision deficiency or grayscale print on the figure canvas without modifying exported data."),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                ui.horizontal_wrapped(|ui| {
                    for (wid, lbl, filter) in [
                        ("prefs.appearance.cvd.normal", if locale.starts_with("zh") { "正常视觉" } else { "Normal" }, CanvasPreviewFilter::Normal),
                        ("prefs.appearance.cvd.protanopia", "Protanopia", CanvasPreviewFilter::Protanopia),
                        ("prefs.appearance.cvd.deuteranopia", "Deuteranopia", CanvasPreviewFilter::Deuteranopia),
                        ("prefs.appearance.cvd.tritanopia", "Tritanopia", CanvasPreviewFilter::Tritanopia),
                        ("prefs.appearance.cvd.grayscale", "Grayscale", CanvasPreviewFilter::GrayscalePrint),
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
                title: "Compact toolbar",
                description: Some("Use a single-row toolbar with dropdown groups (also activates automatically when window height is below 560 pt)."),
                tooltip: None,
                enabled: true,
                compact: false,
            },
            |ui, meta| {
                let mut compact = app.compact_toolbar;
                let chk = ui.checkbox(&mut compact, "Compact one-row toolbar");
                FormCtx::modal(ui, tokens, meta).record_checkbox(&chk, "prefs.appearance.compact_toolbar", "Compact one-row toolbar", compact);
                if chk.changed() {
                    intents.push(UiIntent::SetCompactToolbar { compact });
                }
            },
        );
    });

    ui.add_space(tokens.metrics.space_lg);
    ui.label(
        egui::RichText::new(format!("Active font book: proportional + tabular monospace metrics ({scale_pct:.0}%)"))
            .size(tokens.metrics.font_ui_small_pt)
            .color(tokens.text_muted),
    );
}

fn render_prefs_language(ui: &mut Ui, locale: &str, body_w: f32, tokens: &Tokens, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    settings_card(ui, tokens, Some(tr(locale, "prefs.language.heading")), |ui| {
        ui.add(
            egui::Label::new(
                egui::RichText::new(tr(locale, "prefs.language.subtitle")).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted),
            )
            .wrap(),
        );
        ui.add_space(tokens.metrics.space_lg);

        // Strictly display the 14 non-RTL Beta active locales (`BETA_ACTIVE_LOCALES`).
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
            "Search shortcuts",
            &state.preferences.shortcut_search,
            true,
        );

        let ui_only_lbl = tr(locale, "prefs.shortcuts.ui_only");
        let ui_only_chk = ui.checkbox(&mut state.preferences.shortcuts_ui_only, ui_only_lbl);
        FormCtx::modal(ui, tokens, meta).record_checkbox(&ui_only_chk, "prefs.shortcuts.ui_only", ui_only_lbl, state.preferences.shortcuts_ui_only);

        if app_button(
            ui,
            meta,
            AppBtn {
                widget_id: "prefs.shortcuts.reset_all",
                label: tr(locale, "prefs.shortcuts.reset_all"),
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
        ui.label(egui::RichText::new("Select any command below to rebind its keyboard shortcut.").color(tokens.text_muted));
    }

    if let Some(err) = &state.preferences.shortcut_conflict_error {
        let err_resp = ui.add(egui::Label::new(egui::RichText::new(err).color(tokens.link_red).strong()).wrap());
        FormCtx::modal(ui, tokens, meta).record_text(&err_resp, "prefs.shortcuts.conflict", err);
        ui.add_space(4.0);
    }

    ui.separator();
    let needle = state.preferences.shortcut_search.trim().to_ascii_lowercase();
    let matching: Vec<&ShortcutBinding> = active_shortcuts
        .bindings()
        .filter(|binding| {
            if state.preferences.shortcuts_ui_only && !binding.is_ui {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            binding.command_id.to_ascii_lowercase().contains(&needle)
                || binding.label.to_ascii_lowercase().contains(&needle)
                || binding.active_combo.to_ascii_lowercase().contains(&needle)
        })
        .collect();

    let row_h = 24.0_f32;
    let list_w = (body_w - 22.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("prefs.shortcuts.list")
        .max_height(150.0)
        .auto_shrink([false, true])
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
        .show_rows(ui, row_h, matching.len(), |ui, row_range| {
            ui.set_width(list_w);
            ui.set_max_width(list_w);
            for idx in row_range {
                let Some(&binding) = matching.get(idx) else {
                    continue;
                };
                let selected = state.preferences.selected_shortcut_command.as_deref() == Some(binding.command_id.as_str());
                let combo_txt = if binding.active_combo.is_empty() { "(Unbound)" } else { binding.active_combo.as_str() };
                let custom_tag = if binding.is_customized() { " *" } else { "" };
                let row_lbl = format!("{} [{}] — {combo_txt}{custom_tag}", binding.label, binding.command_id);
                let btn = egui::Button::new(egui::RichText::new(&row_lbl).small())
                    .fill(if selected { tokens.active_bg } else { tokens.surface_bg })
                    .stroke(crate::egui_shell::ui_kit::control_stroke(tokens, true, selected, false));
                let resp = ui.add_sized([list_w, 22.0], btn);
                FormCtx::modal(ui, tokens, meta).record_if_visible(
                    &resp,
                    &format!("prefs.shortcuts.row.{}", binding.command_id),
                    "option",
                    &row_lbl,
                    Some(binding.command_id.as_str()),
                    Some(json!({ "combo": binding.active_combo, "is_ui": binding.is_ui, "selected": selected })),
                    true,
                    None,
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
        ui.label(egui::RichText::new(format!("Editing: {cmd_id}")).strong());
        let combo_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.preferences.shortcut_combo_draft).desired_width(140.0))
        });
        FormCtx::modal(ui, tokens, meta).record_input(
            &combo_resp,
            "prefs.shortcuts.combo_input",
            "Key combo",
            &state.preferences.shortcut_combo_draft,
            true,
        );

        let cap_lbl = if state.preferences.shortcut_capture_armed { "Listening…" } else { "Capture Keys" };
        if app_button(
            ui,
            meta,
            AppBtn {
                widget_id: "prefs.shortcuts.capture",
                label: cap_lbl,
                command_id: None,
                selected: state.preferences.shortcut_capture_armed,
                enabled: true,
                disabled_reason: None,
            },
            tokens,
        )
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
            validate_and_queue_shortcut(active_shortcuts, state, cmd_id, binding_opt, intents);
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
                state.preferences.shortcut_conflict_error = Some(format!("Shortcut `{normalized}` conflicts with `{other_cmd}`"));
            } else {
                state.preferences.shortcut_conflict_error = None;
                state.preferences.shortcut_combo_draft = normalized.clone();
                intents.push(UiIntent::SetShortcutBinding { command_id: cmd_id.into(), combo: normalized });
            }
        }
    }
}

fn capture_keyboard_combo(ctx: &Context) -> Option<String> {
    ctx.input(|input| {
        for ev in &input.events {
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev
                && let Some(key_name) = map_egui_key_name(*key)
            {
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
                return Some(parts.join("+"));
            }
        }
        None
    })
}

const fn map_egui_key_name(key: Key) -> Option<&'static str> {
    match key {
        Key::A => Some("A"),
        Key::B => Some("B"),
        Key::C => Some("C"),
        Key::D => Some("D"),
        Key::E => Some("E"),
        Key::F => Some("F"),
        Key::G => Some("G"),
        Key::H => Some("H"),
        Key::I => Some("I"),
        Key::J => Some("J"),
        Key::K => Some("K"),
        Key::L => Some("L"),
        Key::M => Some("M"),
        Key::N => Some("N"),
        Key::O => Some("O"),
        Key::P => Some("P"),
        Key::Q => Some("Q"),
        Key::R => Some("R"),
        Key::S => Some("S"),
        Key::T => Some("T"),
        Key::U => Some("U"),
        Key::V => Some("V"),
        Key::W => Some("W"),
        Key::X => Some("X"),
        Key::Y => Some("Y"),
        Key::Z => Some("Z"),
        Key::Num0 => Some("0"),
        Key::Num1 => Some("1"),
        Key::Num2 => Some("2"),
        Key::Num3 => Some("3"),
        Key::Num4 => Some("4"),
        Key::Num5 => Some("5"),
        Key::Num6 => Some("6"),
        Key::Num7 => Some("7"),
        Key::Num8 => Some("8"),
        Key::Num9 => Some("9"),
        Key::F1 => Some("F1"),
        Key::F2 => Some("F2"),
        Key::F3 => Some("F3"),
        Key::F4 => Some("F4"),
        Key::F5 => Some("F5"),
        Key::F6 => Some("F6"),
        Key::F7 => Some("F7"),
        Key::F8 => Some("F8"),
        Key::F9 => Some("F9"),
        Key::F10 => Some("F10"),
        Key::F11 => Some("F11"),
        Key::F12 => Some("F12"),
        _ => None,
    }
}
