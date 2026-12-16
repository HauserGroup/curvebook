//! Focus-aware window-shortcut suppression helpers.
//!
//! Distinguishes active `TextEdit` focus from non-text widget focus (buttons, sheet tabs,
//! Navigator rows) so window shortcuts dispatch cleanly on non-text controls while text fields
//! keep bare keys, `Shift`-only keys, and `Alt`/`AltGr` (`ctrl && alt`) character entry for
//! scientific symbols (`µ`, `±`, `°`) and accented European characters.

use egui::{Context, Key, Modifiers};

/// Return `true` when `key` is a character-producing key (letters, digits, space, punctuation)
/// that `Alt` (macOS Option) or `AltGr` (`ctrl && alt` on Windows/Linux) can map to a composed
/// symbol such as `µ`, `±`, `°`, or an accented letter.
#[must_use]
const fn is_character_key(key: Key) -> bool {
    matches!(
        key,
        Key::A
            | Key::B
            | Key::C
            | Key::D
            | Key::E
            | Key::F
            | Key::G
            | Key::H
            | Key::I
            | Key::J
            | Key::K
            | Key::L
            | Key::M
            | Key::N
            | Key::O
            | Key::P
            | Key::Q
            | Key::R
            | Key::S
            | Key::T
            | Key::U
            | Key::V
            | Key::W
            | Key::X
            | Key::Y
            | Key::Z
            | Key::Num0
            | Key::Num1
            | Key::Num2
            | Key::Num3
            | Key::Num4
            | Key::Num5
            | Key::Num6
            | Key::Num7
            | Key::Num8
            | Key::Num9
            | Key::Space
            | Key::Colon
            | Key::Comma
            | Key::Backslash
            | Key::Slash
            | Key::Pipe
            | Key::Questionmark
            | Key::Exclamationmark
            | Key::OpenBracket
            | Key::CloseBracket
            | Key::OpenCurlyBracket
            | Key::CloseCurlyBracket
            | Key::Backtick
            | Key::Minus
            | Key::Period
            | Key::Plus
            | Key::Equals
            | Key::Semicolon
            | Key::Quote
    )
}

/// Return `true` when the currently focused `egui` widget is a `TextEdit` (has stored
/// `egui::text_edit::TextEditState`), as opposed to a button, tab, or Navigator tree row.
#[must_use]
pub fn is_text_edit_focused(ctx: &Context) -> bool {
    let focused_id = ctx.memory(|m| m.focused());
    focused_id.is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}

/// Return `true` when a window-level keyboard shortcut should be suppressed to preserve typing
/// in an active text-input control.
///
/// - When `text_edit_focused` is `true`:
///   - Always allows `Escape` (`false`) so dialogs, inline editors, and overlays can dismiss.
///   - Suppresses bare keys (no `Ctrl`/`Alt`/`Cmd`), `Shift`-only keys, and `Alt`/`AltGr`
///     (`ctrl && alt`, without `mac_cmd`) character keys so special characters (`µ`, `±`, `°`,
///     accented European characters) always type into the active field.
/// - When `text_edit_focused` is `false` (focus is on a sheet tab, Navigator row, button, or
///   nowhere): returns `false` so window shortcuts dispatch normally.
#[must_use]
pub fn should_suppress_window_shortcut_for_focus(text_edit_focused: bool, modifiers: Modifiers, key: Key) -> bool {
    if !text_edit_focused || key == Key::Escape {
        return false;
    }
    let has_primary_cmd = modifiers.ctrl || modifiers.command || modifiers.mac_cmd;
    if !has_primary_cmd && !modifiers.alt {
        return true;
    }
    if modifiers.alt && !modifiers.mac_cmd && is_character_key(key) {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_edit_focus_suppresses_bare_shift_and_alt_or_altgr_character_keys_but_allows_escape() {
        // Bare key & Shift-only key in a TextEdit must be suppressed.
        assert!(should_suppress_window_shortcut_for_focus(true, Modifiers::NONE, Key::K));
        assert!(should_suppress_window_shortcut_for_focus(true, Modifiers::SHIFT, Key::S));

        // Alt (macOS Option: e.g., Option+M -> µ) and Alt+Shift (e.g., Option+Shift+= -> ±).
        assert!(should_suppress_window_shortcut_for_focus(true, Modifiers::ALT, Key::M));
        assert!(should_suppress_window_shortcut_for_focus(true, Modifiers::ALT | Modifiers::SHIFT, Key::Equals));
        assert!(should_suppress_window_shortcut_for_focus(true, Modifiers::ALT | Modifiers::SHIFT, Key::Num8));

        // AltGr on Windows/Linux arrives as Ctrl+Alt (with command=true on non-macOS).
        let alt_gr = Modifiers { alt: true, ctrl: true, shift: false, mac_cmd: false, command: true };
        assert!(should_suppress_window_shortcut_for_focus(true, alt_gr, Key::M));
        assert!(should_suppress_window_shortcut_for_focus(true, alt_gr, Key::E));

        // Escape must always be allowed through so inline editors / modals can dismiss.
        assert!(!should_suppress_window_shortcut_for_focus(true, Modifiers::NONE, Key::Escape));
    }

    #[test]
    fn non_text_control_focus_allows_window_shortcuts_including_ctrl_s_and_ctrl_k() {
        let ctrl_cmd = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
        assert!(!should_suppress_window_shortcut_for_focus(false, ctrl_cmd, Key::S));
        assert!(!should_suppress_window_shortcut_for_focus(false, ctrl_cmd, Key::K));
        assert!(!should_suppress_window_shortcut_for_focus(false, Modifiers::NONE, Key::F2));
        assert!(!should_suppress_window_shortcut_for_focus(false, Modifiers::ALT, Key::M));
    }

    #[test]
    fn is_text_edit_focused_distinguishes_text_edit_from_button_focus() {
        let ctx = Context::default();
        let mut text = String::from("10 uM");
        let mut btn_id = egui::Id::NULL;
        let mut edit_id = egui::Id::NULL;

        // Pass 1: focus the button (non-text control).
        let mut out1 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let btn = ui.button("Sheet Tab");
            btn_id = btn.id;
            btn.request_focus();
            let edit = ui.add(super::super::singleline_text_edit(&mut text));
            edit_id = edit.id;
        });
        out1.textures_delta.clear();
        assert!(ctx.memory(|m| m.has_focus(btn_id)));
        assert!(!is_text_edit_focused(&ctx), "focused button must not count as TextEdit focus");

        // Pass 2: focus the TextEdit.
        let mut out2 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = ui.button("Sheet Tab");
            let edit = ui.add(super::super::singleline_text_edit(&mut text));
            edit.request_focus();
        });
        out2.textures_delta.clear();
        assert!(ctx.memory(|m| m.has_focus(edit_id)));
        assert!(is_text_edit_focused(&ctx), "focused TextEdit must report text_edit_focused = true");
    }
}
