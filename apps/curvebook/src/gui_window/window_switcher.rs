//! Multi-window switcher strip (`V4.6`, `V8.5`, `I6.8`).
//!
//! Renders localized window tabs with the canonical `" •"` unsaved dot marker and `>= 24×24 pt`
//! token-styled close targets backed by `ui_kit::show_tooltip`.

use curvebook_ui_egui::egui_shell::Tokens;
use curvebook_ui_egui::egui_shell::ui_kit::{self, ButtonRole, ButtonSpec, ButtonWidth};
use curvebook_ui_egui::{NoticeKey, NoticeSeverity, ZLayer, i18n};
use eframe::egui;

use super::CurveBookNativeApp;
use crate::desktop_host::{DesktopHostEvent, DesktopWindowId, DesktopWindowSession};

impl CurveBookNativeApp {
    /// Returns `true` when the multi-window switcher strip is currently displayed (`window_count() > 1`).
    #[must_use]
    pub fn is_window_switcher_visible(&self) -> bool {
        self.runtime.window_count() > 1
    }

    /// Returns `(switch_button_rect, close_button_rect)` in logical points for `window_id` from the last rendered frame.
    #[must_use]
    pub fn window_switcher_button_rects(&self, window_id: DesktopWindowId) -> Option<(egui::Rect, egui::Rect)> {
        self.frame.window_switcher_rects.get(&window_id).copied()
    }

    pub(crate) fn window_switcher_labels(win: &DesktopWindowSession, win_id: DesktopWindowId, locale: &str) -> (String, String) {
        let base_name = win
            .app()
            .session()
            .file_path()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map_or_else(|| i18n::tr(locale, "window.switcher.untitled").replace("{n}", &win_id.0.to_string()), ToOwned::to_owned);
        let dirty_mark = if win.has_unsaved_changes() { " •" } else { "" };
        let recovered_mark =
            if win.recovered_from_crash() { format!(" {}", i18n::tr(locale, "window.switcher.recovered_tag")) } else { String::new() };
        (format!("{base_name}{dirty_mark}{recovered_mark}"), base_name)
    }

    pub(super) fn apply_window_switcher_action(
        &mut self,
        ctx: &egui::Context,
        switch_target: Option<DesktopWindowId>,
        close_target: Option<DesktopWindowId>,
    ) {
        if let Some(target_id) = switch_target {
            if let Some(prev_id) = self.runtime.focused_window_id()
                && prev_id != target_id
                && !self.has_active_background_task_on(prev_id)
                && self.flush_open_edits(Some(ctx), prev_id).is_err()
            {
                ctx.request_repaint();
                return;
            }
            if let Ok(changed) = self.runtime.focus_window(target_id)
                && changed
            {
                self.lifecycle.close_dialog_open = false;
                self.lifecycle.quit_in_progress = false;
                self.on_active_window_switched();
            }
            ctx.request_repaint();
        }
        if let Some(target_id) = close_target {
            self.lifecycle.quit_in_progress = false;
            if self.flush_open_edits(Some(ctx), target_id).is_err() {
                ctx.request_repaint();
                return;
            }
            match self.runtime.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: target_id, force: false }) {
                Ok(outcome) => self.apply_close_outcome(Some(ctx), &outcome),
                Err(err) => {
                    self.set_window_notice(target_id, NoticeSeverity::Error, err, None, Some(NoticeKey::Operation(String::from("window.close"))))
                }
            }
            ctx.request_repaint();
        }
    }

    pub(super) fn render_window_switcher_strip(&mut self, ui: &mut egui::Ui) {
        self.frame.window_switcher_rects.clear();
        if self.runtime.window_count() <= 1 {
            return;
        }
        let ids = self.runtime.window_ids();
        let focused_id = self.runtime.focused_window_id();
        let (tokens, locale) = focused_id.and_then(|id| self.runtime.window(id).ok()).map_or_else(
            || (Tokens::for_mode(curvebook_ui_egui::theme::UiThemeMode::Light), String::from("en")),
            |w| (Tokens::from_theme_spec(&w.app().theme, &w.app().locale), w.app().locale.clone()),
        );
        let m = tokens.metrics;
        let strip_h = m.min_toolbar_target_pt;
        let close_side = m.min_hit_target_pt;
        let heading = i18n::tr(&locale, "window.switcher.heading").replace("{count}", &ids.len().to_string());
        let mut switch_target: Option<DesktopWindowId> = None;
        let mut close_target: Option<DesktopWindowId> = None;

        egui::Panel::top("desktop.window_switcher").exact_size(strip_h).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = m.space_xs;
                ui.label(egui::RichText::new(&heading).size(m.font_ui_small_pt).strong().color(tokens.text_strong));
                for win_id in ids {
                    let Ok(win) = self.runtime.window(win_id) else {
                        continue;
                    };
                    let (label, base_name) = Self::window_switcher_labels(win, win_id, &locale);
                    let is_focused = focused_id == Some(win_id);

                    let mut switch_spec = ButtonSpec::new(&label);
                    switch_spec.widget_id = "desktop.window_switcher.tab";
                    switch_spec.selected = is_focused;
                    switch_spec.height = close_side;
                    switch_spec.font_size = m.font_ui_small_pt;
                    switch_spec.z_layer = ZLayer::Workspace;
                    let (switch_resp, switch_clicked) = ui_kit::button(ui, &tokens, None, ButtonRole::Toggle, switch_spec);
                    if switch_clicked {
                        switch_target = Some(win_id);
                    }

                    let close_tip = i18n::tr(&locale, "window.switcher.close_tooltip").replace("{name}", &base_name);
                    let mut close_spec = ButtonSpec::new("×");
                    close_spec.widget_id = "desktop.window_switcher.close";
                    close_spec.width = ButtonWidth::Fixed(close_side);
                    close_spec.height = close_side;
                    close_spec.font_size = m.font_ui_body_pt;
                    close_spec.tooltip = Some(&close_tip);
                    close_spec.a11y_label_override = Some(&close_tip);
                    close_spec.z_layer = ZLayer::Workspace;
                    let (close_resp, close_clicked) = ui_kit::button(ui, &tokens, None, ButtonRole::Ghost, close_spec);
                    if close_clicked {
                        close_target = Some(win_id);
                    }
                    if let (Some(sw), Some(cl)) = (switch_resp, close_resp) {
                        self.frame.window_switcher_rects.insert(win_id, (sw.rect, cl.rect));
                    }
                }
            });
        });

        self.apply_window_switcher_action(ui.ctx(), switch_target, close_target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_host::{DesktopHostConfig, DesktopHostRuntime};
    use curvebook_ui_egui::interaction::ViewportMetrics;
    use eframe::egui::{Pos2, Rect, vec2};

    #[test]
    fn window_switcher_uses_dot_dirty_mark_and_24pt_close_targets() -> Result<(), String> {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
        let w1 = rt.open_window(None, ViewportMetrics::default())?;
        let w2 = rt.open_window(None, ViewportMetrics::default())?;
        rt.window_mut(w1)?
            .app_mut()
            .execute_command("sheet.createData", serde_json::json!({ "kind": "column", "title": "Dirty Data", "cols": 2, "rows": 3 }))
            .map_err(|e| e.to_string())?;

        let (dirty_lbl, _) = CurveBookNativeApp::window_switcher_labels(rt.window(w1)?, w1, "en");
        assert!(dirty_lbl.contains(" •"), "V8.5: dirty window label must use dot marker ` •`, got `{dirty_lbl}`");
        assert!(!dirty_lbl.contains(" *"), "V8.5: dirty window label must not use legacy ` *`, got `{dirty_lbl}`");
        assert!(dirty_lbl.starts_with("Untitled "), "localized untitled fallback expected, got `{dirty_lbl}`");

        let mut app = CurveBookNativeApp::new(rt, w1, None);
        let ctx = egui::Context::default();
        for step in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                time: Some(f64::from(step) * 0.05),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                app.render_window_switcher_strip(ui);
            });
            out.textures_delta.clear();
        }
        assert!(app.is_window_switcher_visible());
        for wid in [w1, w2] {
            let (_tab_rect, close_rect) = app.window_switcher_button_rects(wid).ok_or("missing switcher rects")?;
            assert!(
                close_rect.width() >= 24.0 && close_rect.height() >= 24.0,
                "V4.6/I6.8: window close button must be >= 24x24 pt, got {}x{}",
                close_rect.width(),
                close_rect.height()
            );
        }
        Ok(())
    }
}
