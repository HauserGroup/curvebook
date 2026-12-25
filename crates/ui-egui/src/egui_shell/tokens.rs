//! Re-exported canonical WCAG 2.2 AA/AAA theme, semantic status, scientific palette, and
//! typography tokens from [`curvebook_ui_kit::tokens`].

pub use curvebook_ui_kit::tokens::*;

#[cfg(test)]
mod tests {
    use egui::Color32;

    use super::{Tokens, color32_to_rgba8};
    use crate::theme::UiThemeMode;

    #[test]
    fn v7_2_pressed_state_steps_past_hover_and_never_reuses_selected() {
        use crate::egui_shell::ui_kit::{ButtonRole, role_colors};
        let cr = |a: Color32, b: Color32| color32_to_rgba8(a).contrast_ratio(color32_to_rgba8(b));
        for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
            let t = Tokens::for_mode(mode);

            // Each step moves further from the surface it sits on: rest -> hover -> pressed.
            for (surface, bg) in [("surface_backdrop", t.surface_backdrop), ("surface_card", t.surface_card)] {
                assert!(cr(t.pressed_bg, bg) > cr(t.hover_bg, bg), "{mode:?}: pressed_bg must step past hover_bg on {surface}");
            }
            assert!(cr(t.toolbar_pressed_bg(), t.app_bar) > cr(t.toolbar_hover_bg(), t.app_bar), "{mode:?}: toolbar press must step past hover");
            assert!(
                cr(t.on_accent, t.accent_pressed) > cr(t.on_accent, t.accent_hover)
                    && cr(t.on_accent, t.accent_hover) > cr(t.on_accent, t.accent_strong),
                "{mode:?}: primary rest -> hover -> pressed must darken behind on_accent"
            );
            assert_ne!(t.toolbar_pressed_bg(), t.toolbar_active_bg(), "{mode:?}: toolbar press must not look toggled");

            // Every role shows distinct rest, hover, and pressed fills, and pressed never borrows the selected fill.
            let roles = [
                ButtonRole::Primary,
                ButtonRole::Secondary,
                ButtonRole::DestructiveSecondary,
                ButtonRole::Ghost,
                ButtonRole::Toggle,
                ButtonRole::Picker,
            ];
            for role in roles {
                for selected in [false, true] {
                    let fill = |hovered: bool, pressed: bool| {
                        role_colors(&t, role, selected, true, hovered, pressed, crate::egui_shell::ui_kit::ButtonBorder::None).0
                    };
                    let (rest, hover, pressed) = (fill(false, false), fill(true, false), fill(true, true));
                    assert!(
                        rest != hover && hover != pressed && rest != pressed,
                        "{mode:?} {role:?} selected={selected}: rest/hover/pressed must differ"
                    );
                    if selected && matches!(role, ButtonRole::Toggle | ButtonRole::Picker | ButtonRole::Ghost) {
                        assert_ne!(pressed, t.active_bg, "{mode:?} {role:?}: pressed must not reuse the selected fill");
                    }
                }
            }
        }
    }

    #[test]
    fn mv_role_cat_badges_preserve_ui_inspect_and_wcag_across_themes() -> Result<(), Box<dyn std::error::Error>> {
        use crate::UiApp;
        use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype, VariableRole};
        use curvebook_engine::Session;

        let mut doc = ProjectDocument::new("Role Badge Audit")?;
        let mut mv = MultipleVariablesTable::new(4, 3)?;
        for (i, (title, role)) in [
            ("Response", VariableRole::Continuous),
            ("Cohort", VariableRole::Categorical),
            ("SampleID", VariableRole::Label),
            ("LogRatio", VariableRole::Continuous),
        ]
        .into_iter()
        .enumerate()
        {
            let var = mv.variables.get_mut(i).ok_or("missing mv variable")?;
            var.title = title.into();
            var.role = role;
        }
        mv.variables.get_mut(3).ok_or("missing calculated variable")?.set_calculated_formula("log(A)");
        for r in 0..3_usize {
            let row_val = f64::from(u32::try_from(r)? + 1);
            if let Some(cell) = mv.variables.first_mut().and_then(|v| v.cells.get_mut(r)) {
                *cell = Cell::number(row_val * 10.0);
            }
            if let Some(cell) = mv.variables.get_mut(1).and_then(|v| v.cells.get_mut(r)) {
                *cell = Cell::text(if r % 2 == 0 { "Ctrl" } else { "Drug" });
            }
            if let Some(cell) = mv.variables.get_mut(2).and_then(|v| v.cells.get_mut(r)) {
                *cell = Cell::text(format!("S{}", r + 1));
            }
            if let Some(cell) = mv.variables.get_mut(3).and_then(|v| v.cells.get_mut(r)) {
                *cell = Cell::number(row_val);
            }
        }
        doc.add_data_sheet(DataSheet::new("data-mv", "Observational Cohort", TableArchetype::MultipleVariables(mv))?)?;
        doc.active_sheet_id = Some(SheetId::from("data-mv"));

        let mut app = UiApp::from_session(Session::from_document(doc));
        for mode in UiThemeMode::ALL {
            app.set_theme_mode(mode);
            assert!(Tokens::for_mode(mode).contrast_violations().is_empty(), "{mode:?} contrast violations");
            let inspect_raw = app.dispatch_control_line(r#"{"id":"insp","method":"ui.inspect","params":{"include_bounds":true}}"#);
            let inspect: serde_json::Value = serde_json::from_str(&inspect_raw)?;
            assert!(inspect["ok"].as_bool().unwrap_or(false), "{mode:?} ui.inspect failed: {inspect_raw}");
            let snap: crate::inspect::UiTreeSnapshot = serde_json::from_value(inspect["result"].clone())?;
            for (idx, expected_substr) in [(0, "NUM"), (1, "CAT"), (2, "LBL"), (3, "FX=")] {
                let wid = format!("mv_formula.role_badge.{idx}");
                let entry = snap.find_widget(&wid).ok_or_else(|| format!("{mode:?} missing {wid}"))?;
                let bounds = entry.bounds.ok_or_else(|| format!("{mode:?} missing bounds on {wid}"))?;
                assert_eq!(entry.role, "button", "{mode:?} {wid} role");
                assert!(entry.label.contains(expected_substr), "{mode:?} {wid} label={:?} missing {expected_substr}", entry.label);
                assert!(entry.enabled, "{mode:?} {wid} must be enabled");
                assert!(bounds[2] > 0.0 && bounds[3] >= 24.0, "{mode:?} {wid} bounds={bounds:?}");
            }
        }
        Ok(())
    }
}
