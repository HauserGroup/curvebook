//! Focus-aware window-shortcut suppression helpers.
//!
//! Distinguishes active `TextEdit` focus from non-text widget focus (buttons, sheet tabs,
//! Navigator rows) so window shortcuts dispatch cleanly on non-text controls while text fields
//! keep bare keys, `Shift`-only keys, and `Alt`/`AltGr` (`ctrl && alt`) character entry for
//! scientific symbols (`µ`, `±`, `°`) and accented European characters.

use egui::{Context, Id, Key, Modifiers};

#[derive(Clone, Debug, PartialEq, Eq)]
struct SavedModalOpener {
    modal_id: Id,
    opener_id: Option<Id>,
    sheet_id_at_open: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SavedPopoverOpener {
    opener_id: Id,
    last_pass: u64,
}

const LAST_NON_MODAL_FOCUS_KEY: &str = "curvebook.a11y.last_non_modal_focus";
const ACTIVE_MODAL_OPENERS_KEY: &str = "curvebook.a11y.active_modal_openers";
const POPOVER_OPENER_PREFIX: &str = "curvebook.a11y.popover_opener";
const MODAL_ENTER_PASSTHROUGH_KEY: &str = "curvebook.a11y.modal_enter_passthrough";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ModalEnterPassthroughHint {
    id: Id,
    pass_nr: u64,
}

/// Mark `id` on the current pass as a passive modal choice/navigation control (selected radio,
/// checkbox, active tab, or active segment) whose keyboard focus allows `Key::Enter` to submit
/// the dialog's non-destructive primary button (`I5.2`, Pitfall #21).
pub fn mark_modal_enter_passthrough_focus(ctx: &Context, id: Id) {
    if id == Id::NULL {
        return;
    }
    let pass_nr = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        d.insert_temp(Id::unique(MODAL_ENTER_PASSTHROUGH_KEY), ModalEnterPassthroughHint { id, pass_nr });
    });
}

fn is_modal_enter_passthrough_focus(ctx: &Context, id: Id) -> bool {
    let pass_nr = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<ModalEnterPassthroughHint>(Id::unique(MODAL_ENTER_PASSTHROUGH_KEY)))
        .is_some_and(|h| h.id == id && pass_nr.saturating_sub(h.pass_nr) <= 1)
}

/// Pre-render focus & popup snapshot for `I5.2` modal `Key::Enter` submission.
///
/// Allows `Key::Enter` to activate a modal's non-destructive primary button when nothing is
/// focused or when focus rests on a passive choice/navigation control (radio, checkbox, active
/// tab, active segment), while blocking submission when a `TextEdit` (singleline or multiline),
/// an open dropdown/popup, or a non-passthrough widget (such as `Cancel`, `Apply`, a combobox
/// trigger, or a focused primary button that already handles its own `Enter` click) owns focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModalEnterGuard {
    text_edit_focused_before: bool,
    popup_open_before: bool,
    focused_before: Option<Id>,
}

impl ModalEnterGuard {
    /// Capture keyboard-focus and popup state before rendering the modal's body and footer.
    #[must_use]
    pub fn capture(ctx: &Context) -> Self {
        Self {
            text_edit_focused_before: is_text_edit_focused(ctx),
            popup_open_before: egui::Popup::is_any_open(ctx),
            focused_before: ctx.memory(|m| m.focused()).filter(|&id| id != Id::NULL),
        }
    }

    /// Return `true` when `Key::Enter` may activate the modal's primary button (`I5.2`).
    #[must_use]
    pub fn allows_submit(&self, ctx: &Context) -> bool {
        if self.text_edit_focused_before || is_text_edit_focused(ctx) {
            return false;
        }
        if self.popup_open_before || egui::Popup::is_any_open(ctx) {
            return false;
        }
        let focused_after = ctx.memory(|m| m.focused()).filter(|&id| id != Id::NULL);
        let focus_ok = |id_opt: Option<Id>| id_opt.is_none_or(|id| is_modal_enter_passthrough_focus(ctx, id));
        focus_ok(self.focused_before) && focus_ok(focused_after)
    }

    /// Consume `Key::Enter` (`Modifiers::NONE`) when `enabled` and [`Self::allows_submit`] hold.
    #[must_use]
    pub fn consume_submit_enter(&self, ctx: &Context, enabled: bool) -> bool {
        enabled && self.allows_submit(ctx) && super::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    }
}

/// Remember the currently focused non-modal workspace widget (clearing it when nothing is focused)
/// so opening a modal or popover later can restore focus to the opener (`I3.2`, `I9.1`).
pub fn record_non_modal_focus(ctx: &Context) {
    let key = Id::unique(LAST_NON_MODAL_FOCUS_KEY);
    if let Some(focused) = ctx.memory(|m| m.focused()).filter(|&id| id != Id::NULL) {
        ctx.data_mut(|d| d.insert_temp(key, focused));
    } else {
        ctx.data_mut(|d| d.remove::<Id>(key));
    }
}

/// Snapshot the opener widget `egui::Id` when a modal opens (`I3.2`, `I9.1`), stacked by `modal_id`
/// so dismissing a nested sub-modal restores its own opener without clobbering the parent modal.
pub fn capture_modal_opener_focus(ctx: &Context, modal_id: Id, active_sheet_id: Option<&str>) {
    let key = Id::unique(ACTIVE_MODAL_OPENERS_KEY);
    let mut stack: Vec<SavedModalOpener> = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    if let Some(saved) = stack.iter_mut().find(|s| s.modal_id == modal_id) {
        if saved.sheet_id_at_open.is_none() && active_sheet_id.is_some() {
            saved.sheet_id_at_open = active_sheet_id.map(str::to_owned);
            ctx.data_mut(|d| d.insert_temp(key, stack));
        }
        return;
    }
    let fallback: Option<Id> = ctx.data(|d| d.get_temp(Id::unique(LAST_NON_MODAL_FOCUS_KEY)));
    let opener_id = ctx.memory(|m| m.focused()).filter(|&id| id != Id::NULL).or(fallback);
    stack.push(SavedModalOpener { modal_id, opener_id, sheet_id_at_open: active_sheet_id.map(str::to_owned) });
    ctx.data_mut(|d| d.insert_temp(key, stack));
}

fn restore_modal_opener_focus_inner(ctx: &Context, current_sheet_check: Option<Option<&str>>, suppress_restore: bool) -> bool {
    let key = Id::unique(ACTIVE_MODAL_OPENERS_KEY);
    let saved: Option<SavedModalOpener> = ctx.data_mut(|d| {
        let mut stack: Vec<SavedModalOpener> = d.get_temp(key).unwrap_or_default();
        let top = stack.pop();
        if stack.is_empty() {
            d.remove::<Vec<SavedModalOpener>>(key);
        } else {
            d.insert_temp(key, stack);
        }
        top
    });
    let Some(saved) = saved else {
        return false;
    };
    let sheet_changed = match current_sheet_check {
        Some(current_sheet_id) => match (saved.sheet_id_at_open.as_deref(), current_sheet_id) {
            (Some(before), Some(after)) => before != after,
            (Some(_), None) | (None, Some(_)) => true,
            (None, None) => false,
        },
        None => false,
    };
    if suppress_restore || sheet_changed {
        return false;
    }
    if let Some(opener_id) = saved.opener_id
        && opener_id != Id::NULL
    {
        ctx.memory_mut(|m| m.request_focus(opener_id));
        return true;
    }
    false
}

/// Restore focus to the saved modal opener when a modal closes, unless focus intentionally moved
/// to a newly selected/created sheet or an explicit workspace editor (`I3.2`, `I9.1`).
pub fn restore_modal_opener_focus(ctx: &Context, current_sheet_id: Option<&str>, suppress_restore: bool) -> bool {
    restore_modal_opener_focus_inner(ctx, Some(current_sheet_id), suppress_restore)
}

/// Immediately restore focus to the saved modal opener on Escape/Cancel/Close-X (`I3.2`, `I9.1`).
pub fn restore_modal_opener_focus_on_dismiss(ctx: &Context) -> bool {
    restore_modal_opener_focus_inner(ctx, None, false)
}

/// Record the opener widget `egui::Id` when a popover or menu opens (`I3.2`, `I9.1`).
///
/// Entries are stamped with `ctx.cumulative_pass_nr()` so any popover that closed without
/// calling `clear_popover_opener` or `restore_popover_opener` is overwritten cleanly on reopen.
pub fn capture_popover_opener(ctx: &Context, popup_id: Id, explicit_opener: Option<Id>) {
    let key = Id::unique((POPOVER_OPENER_PREFIX, popup_id));
    let pass_nr = ctx.cumulative_pass_nr();
    if let Some(mut existing) = ctx.data(|d| d.get_temp::<SavedPopoverOpener>(key))
        && pass_nr.saturating_sub(existing.last_pass) <= 2
    {
        existing.last_pass = pass_nr;
        ctx.data_mut(|d| d.insert_temp(key, existing));
        return;
    }
    let opener = explicit_opener.filter(|&id| id != Id::NULL).or_else(|| ctx.memory(|m| m.focused()).filter(|&id| id != Id::NULL));
    if let Some(opener_id) = opener {
        ctx.data_mut(|d| d.insert_temp(key, SavedPopoverOpener { opener_id, last_pass: pass_nr }));
    } else {
        ctx.data_mut(|d| d.remove::<SavedPopoverOpener>(key));
    }
}

/// Clear a popover opener record without moving focus (e.g. when a menu item triggered a new action).
pub fn clear_popover_opener(ctx: &Context, popup_id: Id) {
    let key = Id::unique((POPOVER_OPENER_PREFIX, popup_id));
    ctx.data_mut(|d| d.remove::<SavedPopoverOpener>(key));
}

/// Restore focus to the recorded opener when a popover or menu closes without invoking an action (`I3.2`, `I9.1`).
pub fn restore_popover_opener(ctx: &Context, popup_id: Id) -> bool {
    let key = Id::unique((POPOVER_OPENER_PREFIX, popup_id));
    let saved: Option<SavedPopoverOpener> = ctx.data_mut(|d| {
        let cur = d.get_temp(key);
        d.remove::<SavedPopoverOpener>(key);
        cur
    });
    if is_text_edit_focused(ctx) {
        return false;
    }
    if let Some(saved) = saved
        && saved.opener_id != Id::NULL
    {
        ctx.memory_mut(|m| m.request_focus(saved.opener_id));
        return true;
    }
    false
}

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

    #[test]
    fn modal_and_popover_opener_focus_restores_on_dismiss_unless_sheet_changes() {
        let ctx = Context::default();
        let opener_id = Id::unique("test_opener_btn");
        let inside_id = Id::unique("test_modal_inner");
        let modal_id = Id::unique("test_modal_area");

        // Opener has focus before modal opens.
        ctx.memory_mut(|m| m.request_focus(opener_id));
        record_non_modal_focus(&ctx);
        capture_modal_opener_focus(&ctx, modal_id, Some("ds-1"));

        // Focus moves inside the modal; capturing again must NOT clobber the saved opener.
        ctx.memory_mut(|m| m.request_focus(inside_id));
        capture_modal_opener_focus(&ctx, modal_id, Some("ds-1"));
        assert!(ctx.memory(|m| m.has_focus(inside_id)));

        // Dismissing on the same sheet restores opener focus.
        assert!(restore_modal_opener_focus(&ctx, Some("ds-1"), false));
        assert!(ctx.memory(|m| m.has_focus(opener_id)), "closing modal on same sheet must restore opener focus");

        // When active sheet changes (e.g. newly created ResultSheet), do NOT steal focus back.
        capture_modal_opener_focus(&ctx, modal_id, Some("ds-1"));
        ctx.memory_mut(|m| m.request_focus(inside_id));
        assert!(!restore_modal_opener_focus(&ctx, Some("rs-new"), false));
        assert!(ctx.memory(|m| m.has_focus(inside_id)), "sheet change must not force focus back to old opener");

        // Popover capture & restore round-trip.
        let popup_id = Id::unique("test_popover");
        ctx.memory_mut(|m| m.request_focus(opener_id));
        capture_popover_opener(&ctx, popup_id, None);
        ctx.memory_mut(|m| m.request_focus(inside_id));
        assert!(restore_popover_opener(&ctx, popup_id));
        assert!(ctx.memory(|m| m.has_focus(opener_id)));
    }

    #[test]
    fn non_modal_focus_clears_and_nested_modals_preserve_parent_opener() {
        let ctx = Context::default();
        let field_id = Id::unique("field_a");
        let parent_id = Id::unique("parent_modal");
        let child_id = Id::unique("child_modal");
        let child_opener = Id::unique("child_opener");

        // Typing in field_a, then clicking empty canvas clears fallback so modal Escape does not refocus field_a.
        ctx.memory_mut(|m| m.request_focus(field_id));
        record_non_modal_focus(&ctx);
        ctx.memory_mut(|m| m.surrender_focus(field_id));
        record_non_modal_focus(&ctx);
        capture_modal_opener_focus(&ctx, parent_id, Some("ds-1"));
        assert!(!restore_modal_opener_focus_on_dismiss(&ctx), "cleared fallback must not restore stale field");

        // Nested modal stack restores child opener first and keeps parent opener intact.
        ctx.memory_mut(|m| m.request_focus(field_id));
        capture_modal_opener_focus(&ctx, parent_id, Some("ds-1"));
        ctx.memory_mut(|m| m.request_focus(child_opener));
        capture_modal_opener_focus(&ctx, child_id, Some("ds-1"));
        assert!(restore_modal_opener_focus_on_dismiss(&ctx));
        assert!(ctx.memory(|m| m.has_focus(child_opener)));
        assert!(restore_modal_opener_focus_on_dismiss(&ctx));
        assert!(ctx.memory(|m| m.has_focus(field_id)));
    }

    #[test]
    fn modal_enter_guard_allows_passthrough_and_blocks_text_edit_and_secondary_buttons() {
        let ctx = Context::default();
        let mut text = String::from("hello");
        let mut radio_id = Id::NULL;
        let mut cancel_id = Id::NULL;
        let mut edit_id = Id::NULL;

        // 1. Nothing focused -> allows submit.
        let mut allowed_none = false;
        let mut out0 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let guard = ModalEnterGuard::capture(ui.ctx());
            let r = ui.button("Radio");
            radio_id = r.id;
            let c = ui.button("Cancel");
            cancel_id = c.id;
            let e = ui.add(super::super::singleline_text_edit(&mut text));
            edit_id = e.id;
            allowed_none = guard.allows_submit(ui.ctx());
        });
        out0.textures_delta.clear();
        assert!(allowed_none, "nothing focused should allow modal Enter submit");

        // 2. Passthrough radio focused -> allows submit.
        ctx.memory_mut(|m| m.request_focus(radio_id));
        let mut out1 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = ui.button("Radio");
            if r.has_focus() {
                mark_modal_enter_passthrough_focus(ui.ctx(), r.id);
            }
            let _ = ui.button("Cancel");
            let _ = ui.add(super::super::singleline_text_edit(&mut text));
        });
        out1.textures_delta.clear();
        let mut allowed_radio = false;
        let mut out2 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let guard = ModalEnterGuard::capture(ui.ctx());
            let r = ui.button("Radio");
            if r.has_focus() {
                mark_modal_enter_passthrough_focus(ui.ctx(), r.id);
            }
            let _ = ui.button("Cancel");
            let _ = ui.add(super::super::singleline_text_edit(&mut text));
            allowed_radio = guard.allows_submit(ui.ctx());
        });
        out2.textures_delta.clear();
        assert!(allowed_radio, "focused passthrough radio must allow modal Enter submit");

        // 3. Secondary Cancel button focused -> blocks modal-level Enter submit.
        ctx.memory_mut(|m| m.request_focus(cancel_id));
        let mut allowed_cancel = true;
        let mut out3 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let guard = ModalEnterGuard::capture(ui.ctx());
            let _ = ui.button("Radio");
            let _ = ui.button("Cancel");
            let _ = ui.add(super::super::singleline_text_edit(&mut text));
            allowed_cancel = guard.allows_submit(ui.ctx());
        });
        out3.textures_delta.clear();
        assert!(!allowed_cancel, "focused Cancel button must block modal-level Enter submit");

        // 4. TextEdit focused -> blocks modal-level Enter submit.
        ctx.memory_mut(|m| m.request_focus(edit_id));
        let mut allowed_edit = true;
        let mut out4 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let guard = ModalEnterGuard::capture(ui.ctx());
            let _ = ui.button("Radio");
            let _ = ui.button("Cancel");
            let _ = ui.add(super::super::singleline_text_edit(&mut text));
            allowed_edit = guard.allows_submit(ui.ctx());
        });
        out4.textures_delta.clear();
        assert!(!allowed_edit, "focused TextEdit must block modal-level Enter submit");
    }
}
