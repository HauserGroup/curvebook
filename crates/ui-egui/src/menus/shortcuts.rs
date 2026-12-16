//! Customizable keyboard shortcut registry seeded from engine `cmd::registry()` and `UI_COMMANDS`.

use std::collections::BTreeMap;

use curvebook_engine::cmd::registry;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::menus::ui_commands::UI_COMMANDS;

/// Context scope within which a [`ShortcutBinding`] applies (`RV-75`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutScope {
    /// Applies in every workspace context.
    #[default]
    Global,
    /// Applies when a ResultSheet (or split result pane) is active.
    ResultSheet,
    /// Applies when the active workspace sheet/focus is not a ResultSheet.
    NonResultSheet,
}

impl ShortcutScope {
    /// Returns `true` when two bindings can be active simultaneously (`RV-75`).
    #[must_use]
    pub const fn conflicts_with(self, other: Self) -> bool {
        !matches!((self, other), (Self::ResultSheet, Self::NonResultSheet) | (Self::NonResultSheet, Self::ResultSheet))
    }

    /// Returns `true` when this scope matches the given ResultSheet context.
    #[must_use]
    pub const fn matches_result_sheet(self, on_result_sheet: bool) -> bool {
        match self {
            Self::Global => true,
            Self::ResultSheet => on_result_sheet,
            Self::NonResultSheet => !on_result_sheet,
        }
    }
}

fn default_scope_for_command(command_id: &str) -> ShortcutScope {
    match command_id {
        "table.selectRow" | "table.selectCol" => ShortcutScope::NonResultSheet,
        _ => ShortcutScope::Global,
    }
}

/// A single command's default and currently active keyboard shortcut binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub command_id: String,
    pub label: String,
    pub default_combo: String,
    pub active_combo: String,
    pub is_ui: bool,
    #[serde(default)]
    pub scope: ShortcutScope,
}

impl ShortcutBinding {
    /// Returns `true` when the active shortcut differs from the built-in default.
    #[must_use]
    pub fn is_customized(&self) -> bool {
        self.active_combo != self.default_combo
    }
}

/// Matched command and parameter payload produced by [`ShortcutRegistry::handle_key_combo`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortcutMatch {
    pub command_id: String,
    pub params: Value,
}

/// Execution summary returned by [`crate::UiApp::handle_key_combo`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortcutExecution {
    pub command_id: String,
    pub ui: bool,
    pub result: Value,
}

/// Registry mapping stable command IDs to customizable key combinations with conflict detection.
#[derive(Debug, Clone, Eq, Serialize, Deserialize)]
pub struct ShortcutRegistry {
    bindings: BTreeMap<String, ShortcutBinding>,
    /// Monotonic mutation counter bumped on every binding change (`CB-346`).
    /// Excluded from `Serialize`/`Deserialize` and `PartialEq` so snapshot/wire equality is preserved.
    #[serde(skip, default)]
    revision: u64,
}

impl PartialEq for ShortcutRegistry {
    fn eq(&self, other: &Self) -> bool {
        self.bindings == other.bindings
    }
}

impl Default for ShortcutRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ShortcutRegistry {
    /// Seed the shortcut registry from engine [`curvebook_engine::cmd::registry`] and front-end [`UI_COMMANDS`].
    #[must_use]
    pub fn new() -> Self {
        let mut bindings = BTreeMap::new();
        for spec in registry().specs() {
            let normalized = normalize_shortcut_combo(spec.shortcut).unwrap_or_else(|_| spec.shortcut.trim().to_owned());
            bindings.insert(
                spec.id.to_owned(),
                ShortcutBinding {
                    command_id: spec.id.to_owned(),
                    label: spec.label.to_owned(),
                    default_combo: normalized.clone(),
                    active_combo: normalized,
                    is_ui: false,
                    scope: default_scope_for_command(spec.id),
                },
            );
        }
        for spec in UI_COMMANDS {
            let normalized = normalize_shortcut_combo(spec.shortcut).unwrap_or_else(|_| spec.shortcut.trim().to_owned());
            bindings.insert(
                spec.id.to_owned(),
                ShortcutBinding {
                    command_id: spec.id.to_owned(),
                    label: spec.label.to_owned(),
                    default_combo: normalized.clone(),
                    active_combo: normalized,
                    is_ui: true,
                    scope: default_scope_for_command(spec.id),
                },
            );
        }
        let select_col_default = if cfg!(target_os = "macos") { "Ctrl+Alt+Space" } else { "Ctrl+Space" };
        for (id, label, shortcut) in [
            ("file.save_as", "Save As\u{2026}", "Cmd+Shift+S"),
            ("app.preferences", "Settings", "Cmd+,"),
            ("window.close", "Close Window", "Cmd+W"),
            ("app.quit", "Quit", "Cmd+Q"),
            ("edit.cut", "Cut", "Cmd+X"),
            ("edit.copy", "Copy", "Cmd+C"),
            ("edit.paste", "Paste", "Cmd+V"),
            ("table.selectRow", "Select Row", "Shift+Space"),
            ("table.selectCol", "Select Column", select_col_default),
        ] {
            let normalized = normalize_shortcut_combo(shortcut).unwrap_or_else(|_| shortcut.to_owned());
            bindings.insert(
                id.to_owned(),
                ShortcutBinding {
                    command_id: id.to_owned(),
                    label: label.to_owned(),
                    default_combo: normalized.clone(),
                    active_combo: normalized,
                    is_ui: true,
                    scope: default_scope_for_command(id),
                },
            );
        }
        Self { bindings, revision: 0 }
    }

    /// Monotonic mutation revision bumped whenever shortcut bindings change (`CB-346`).
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Number of commands tracked in the registry.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    /// Whether the registry contains zero bindings.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Look up the [`ShortcutBinding`] for `command_id`.
    #[must_use]
    pub fn get(&self, command_id: &str) -> Option<&ShortcutBinding> {
        self.bindings.get(command_id)
    }

    /// Return the currently active key combination string for `command_id` (empty if unbound).
    #[must_use]
    pub fn active_combo(&self, command_id: &str) -> Option<&str> {
        self.bindings.get(command_id).map(|b| b.active_combo.as_str())
    }

    /// Iterate over all registered bindings in deterministic command-ID order.
    pub fn bindings(&self) -> impl Iterator<Item = &ShortcutBinding> {
        self.bindings.values()
    }

    /// Return the conflicting `command_id` if `combo` is already assigned to another command whose
    /// [`ShortcutScope`] overlaps `exclude_command_id`, including implicit `Shift+<pane.cycle>` reverse
    /// navigation bindings (`RV-75`, `R8`).
    #[must_use]
    pub fn find_conflict(&self, combo: &str, exclude_command_id: Option<&str>) -> Option<&str> {
        let scope = exclude_command_id
            .and_then(|id| self.bindings.get(id))
            .map_or_else(|| exclude_command_id.map_or(ShortcutScope::Global, default_scope_for_command), |b| b.scope);
        self.find_conflict_with_scope(combo, scope, exclude_command_id)
    }

    /// Return the conflicting `command_id` whose [`ShortcutScope`] conflicts with `scope` (`RV-75`, `R8`).
    #[must_use]
    pub fn find_conflict_with_scope(&self, combo: &str, scope: ShortcutScope, exclude_command_id: Option<&str>) -> Option<&str> {
        let Ok(canonical) = normalize_shortcut_combo(combo) else {
            return None;
        };
        if canonical.is_empty() {
            return None;
        }
        if let Some(hit) = self
            .bindings
            .values()
            .find(|b| Some(b.command_id.as_str()) != exclude_command_id && b.scope.conflicts_with(scope) && b.active_combo == canonical)
        {
            return Some(hit.command_id.as_str());
        }
        if exclude_command_id != Some("ui.pane.cycle")
            && let Some(pane_binding) = self.bindings.get("ui.pane.cycle")
            && !pane_binding.active_combo.is_empty()
            && pane_binding.scope.conflicts_with(scope)
            && with_shift_modifier(&pane_binding.active_combo).as_deref() == Some(canonical.as_str())
        {
            return Some("ui.pane.cycle");
        }
        if exclude_command_id == Some("ui.pane.cycle")
            && let Some(shifted) = with_shift_modifier(&canonical)
            && let Some(hit) =
                self.bindings.values().find(|b| b.command_id != "ui.pane.cycle" && b.scope.conflicts_with(scope) && b.active_combo == shifted)
        {
            return Some(hit.command_id.as_str());
        }
        None
    }

    /// Assign a custom key combination `combo` (or `""` to unbind) to `command_id`.
    ///
    /// # Errors
    /// Returns an error when `command_id` is unknown, `combo` has invalid syntax, or another
    /// command already owns the same normalized key combination.
    pub fn set_shortcut(&mut self, command_id: &str, combo: &str) -> Result<(), String> {
        if !self.bindings.contains_key(command_id) {
            return Err(format!("unknown command `{command_id}`"));
        }
        let canonical = normalize_shortcut_combo(combo)?;
        if let Some(conflict_id) = self.find_conflict(&canonical, Some(command_id)) {
            return Err(format!("shortcut `{canonical}` conflicts with command `{conflict_id}`"));
        }
        if let Some(binding) = self.bindings.get_mut(command_id) {
            binding.active_combo = canonical;
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(())
    }

    /// Restore `command_id` back to its built-in default shortcut.
    ///
    /// # Errors
    /// Returns an error if `command_id` is unknown or its default shortcut is currently bound to
    /// another customized command.
    pub fn reset_shortcut(&mut self, command_id: &str) -> Result<(), String> {
        let default_combo =
            self.bindings.get(command_id).map(|b| b.default_combo.clone()).ok_or_else(|| format!("unknown command `{command_id}`"))?;
        if let Some(conflict_id) = self.find_conflict(&default_combo, Some(command_id)) {
            return Err(format!("cannot reset `{command_id}` to `{default_combo}`: conflicts with `{conflict_id}`"));
        }
        if let Some(binding) = self.bindings.get_mut(command_id) {
            binding.active_combo = default_combo;
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(())
    }

    /// Reset all shortcuts across the registry back to their built-in defaults.
    pub fn reset_all(&mut self) {
        for binding in self.bindings.values_mut() {
            binding.active_combo = binding.default_combo.clone();
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// Export customized shortcut overrides (excluding unchanged defaults) as JSON.
    ///
    /// # Errors
    /// Returns an error if JSON serialization fails.
    pub fn export_overrides_json(&self) -> Result<String, String> {
        let overrides: BTreeMap<&str, &str> =
            self.bindings.values().filter(|b| b.is_customized()).map(|b| (b.command_id.as_str(), b.active_combo.as_str())).collect();
        serde_json::to_string_pretty(&overrides).map_err(|err| format!("failed to serialize shortcut overrides: {err}"))
    }

    /// Atomically import customized shortcut overrides from JSON (`{"cmd": "Combo"}` or
    /// `{"overrides": {"cmd": "Combo"}}`).
    ///
    /// Unknown commands are ignored with a warning on stderr so user files across versions stay
    /// loadable, while multi-command shortcut swaps apply cleanly without false conflicts.
    ///
    /// # Errors
    /// Returns an error without mutating `self` if the JSON is invalid, contains non-string or
    /// malformed shortcut values, or introduces duplicate conflicts among bindings.
    pub fn import_overrides_json(&mut self, raw_json: &str) -> Result<usize, String> {
        const MAX_OVERRIDES_JSON_BYTES: usize = 256 * 1024;
        const MAX_OVERRIDE_ENTRIES: usize = 1024;
        const MAX_UNKNOWN_ID_WARNINGS: usize = 10;

        if raw_json.len() > MAX_OVERRIDES_JSON_BYTES {
            return Err(format!("shortcut overrides JSON exceeds maximum size of {MAX_OVERRIDES_JSON_BYTES} bytes"));
        }
        let parsed: Value = serde_json::from_str(raw_json).map_err(|err| format!("invalid shortcut overrides JSON: {err}"))?;
        let Some(root_obj) = parsed.as_object() else {
            return Err(String::from("shortcut overrides JSON must be an object"));
        };
        let overrides_map = match root_obj.get("overrides") {
            Some(Value::Object(inner)) if root_obj.len() == 1 || !self.bindings.contains_key("overrides") => inner,
            Some(other) if !self.bindings.contains_key("overrides") => {
                return Err(format!("shortcut overrides 'overrides' field must be an object, got {other}"));
            }
            _ => root_obj,
        };
        if overrides_map.len() > MAX_OVERRIDE_ENTRIES {
            return Err(format!("shortcut overrides map exceeds maximum of {MAX_OVERRIDE_ENTRIES} entries"));
        }

        let mut parsed_entries = Vec::with_capacity(overrides_map.len());
        let mut unknown_warnings = 0usize;
        for (command_id, combo_val) in overrides_map {
            let Some(combo) = combo_val.as_str() else {
                return Err(format!("shortcut override for `{command_id}` must be a string"));
            };
            if self.bindings.contains_key(command_id) {
                parsed_entries.push((command_id.as_str(), combo));
            } else {
                if unknown_warnings < MAX_UNKNOWN_ID_WARNINGS {
                    eprintln!("warning: ignoring shortcut override for unknown command `{command_id}`");
                }
                unknown_warnings += 1;
            }
        }
        if unknown_warnings > MAX_UNKNOWN_ID_WARNINGS {
            eprintln!("warning: suppressed {} additional unknown shortcut command IDs", unknown_warnings - MAX_UNKNOWN_ID_WARNINGS);
        }

        let mut staged = self.clone();
        staged.reset_all();
        // Clear existing bindings for overridden commands first so shortcut swaps succeed cleanly.
        for &(command_id, _) in &parsed_entries {
            if let Some(binding) = staged.bindings.get_mut(command_id) {
                binding.active_combo.clear();
            }
        }

        let mut applied = 0usize;
        for &(command_id, combo) in &parsed_entries {
            staged.set_shortcut(command_id, combo)?;
            applied += 1;
        }

        *self = staged;
        Ok(applied)
    }

    /// Resolve a keyboard combination (such as `"F6"`, `"Shift+F6"`, `"Cmd+K"`, or a custom
    /// binding) into its target command ID and parameters (defaulting to non-ResultSheet context).
    #[must_use]
    pub fn handle_key_combo(&self, combo: &str) -> Option<ShortcutMatch> {
        self.handle_key_combo_for_context(combo, false)
    }

    /// Resolve a keyboard combination against bindings valid in the given ResultSheet context (`RV-75`).
    #[must_use]
    pub fn handle_key_combo_for_context(&self, combo: &str, on_result_sheet: bool) -> Option<ShortcutMatch> {
        let canonical = normalize_shortcut_combo(combo).ok()?;
        if canonical.is_empty() {
            return None;
        }

        let mut matched: Vec<&ShortcutBinding> =
            self.bindings.values().filter(|b| b.active_combo == canonical && b.scope.matches_result_sheet(on_result_sheet)).collect();
        matched.sort_by_key(|b| if b.scope == ShortcutScope::Global { 1 } else { 0 });
        if let Some(binding) = matched.into_iter().next() {
            let params = if binding.command_id == "ui.pane.cycle" { json!({ "reverse": false }) } else { json!({}) };
            return Some(ShortcutMatch { command_id: binding.command_id.clone(), params });
        }

        if let Some(pane_binding) = self.bindings.get("ui.pane.cycle")
            && pane_binding.scope.matches_result_sheet(on_result_sheet)
            && !pane_binding.active_combo.is_empty()
            && let Some(shifted) = with_shift_modifier(&pane_binding.active_combo)
            && canonical == shifted
        {
            return Some(ShortcutMatch { command_id: String::from("ui.pane.cycle"), params: json!({ "reverse": true }) });
        }

        None
    }
}

/// Split a shortcut expression into `+`-delimited tokens while preserving a literal `+` primary key (`R8`).
fn split_shortcut_tokens(trimmed: &str) -> Result<Vec<&str>, String> {
    if trimmed == "+" {
        return Ok(vec!["+"]);
    }
    if let Some(before_plus) = trimmed.strip_suffix('+') {
        let sep_trimmed = before_plus.trim_end();
        if let Some(mods_part) = sep_trimmed.strip_suffix('+') {
            if mods_part.trim().is_empty() {
                return Err(format!("invalid shortcut `{trimmed}`: empty modifier token"));
            }
            let mut out = Vec::new();
            for part in mods_part.split('+') {
                let token = part.trim();
                if token.is_empty() {
                    return Err(format!("invalid shortcut `{trimmed}`: empty key token"));
                }
                out.push(token);
            }
            out.push("+");
            return Ok(out);
        }
        return Err(format!("invalid shortcut `{trimmed}`: empty key token"));
    }
    let mut out = Vec::new();
    for part in trimmed.split('+') {
        let token = part.trim();
        if token.is_empty() {
            return Err(format!("invalid shortcut `{trimmed}`: empty key token"));
        }
        out.push(token);
    }
    Ok(out)
}

/// Normalize a shortcut string into canonical modifier-ordered form (`Cmd+Ctrl+Alt+Shift+<Key>`).
///
/// An empty or whitespace-only string normalizes to `""` (unbound).
///
/// # Errors
/// Returns an error if the shortcut contains empty segments, duplicate or unknown modifiers
/// without a primary key, or multiple primary keys.
pub fn normalize_shortcut_combo(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }

    let mut has_cmd = false;
    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut primary_key: Option<String> = None;

    for token in split_shortcut_tokens(trimmed)? {
        match token.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "meta" | "super" => has_cmd = true,
            "ctrl" | "control" => has_ctrl = true,
            "alt" | "option" | "opt" => has_alt = true,
            "shift" => has_shift = true,
            _ => {
                if primary_key.is_some() {
                    return Err(format!("invalid shortcut `{raw}`: multiple primary keys"));
                }
                primary_key = Some(canonical_key_token(token)?);
            }
        }
    }

    let Some(key) = primary_key else {
        return Err(format!("invalid shortcut `{raw}`: missing non-modifier key"));
    };

    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if has_cmd {
        parts.push("Cmd");
    }
    if has_ctrl {
        parts.push("Ctrl");
    }
    if has_alt {
        parts.push("Alt");
    }
    if has_shift {
        parts.push("Shift");
    }
    parts.push(&key);
    Ok(parts.join("+"))
}

fn canonical_key_token(token: &str) -> Result<String, String> {
    if token.chars().any(char::is_whitespace) {
        return Err(format!("invalid key token `{token}` containing whitespace"));
    }
    let lower = token.to_ascii_lowercase();
    let named = match lower.as_str() {
        "enter" | "return" => Some("Enter"),
        "esc" | "escape" => Some("Escape"),
        "space" | "spacebar" => Some("Space"),
        "tab" => Some("Tab"),
        "backspace" => Some("Backspace"),
        "del" | "delete" => Some("Delete"),
        "ins" | "insert" => Some("Insert"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" | "pgup" => Some("PageUp"),
        "pagedown" | "pgdn" => Some("PageDown"),
        "up" | "arrowup" => Some("Up"),
        "down" | "arrowdown" => Some("Down"),
        "left" | "arrowleft" => Some("Left"),
        "right" | "arrowright" => Some("Right"),
        "+" | "plus" => Some("+"),
        "=" | "equal" | "equals" => Some("="),
        "-" | "minus" => Some("-"),
        "," | "comma" => Some(","),
        _ => None,
    };
    if let Some(canon) = named {
        return Ok(canon.to_owned());
    }
    if let Some(rest) = lower.strip_prefix('f')
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
        && let Ok(num) = rest.parse::<u8>()
        && (1..=24).contains(&num)
    {
        return Ok(format!("F{num}"));
    }
    if token.len() == 1 {
        return Ok(token.to_ascii_uppercase());
    }
    Ok(token.to_owned())
}

fn with_shift_modifier(canonical_combo: &str) -> Option<String> {
    if canonical_combo.split('+').any(|p| p == "Shift") {
        return None;
    }
    normalize_shortcut_combo(&format!("Shift+{canonical_combo}")).ok()
}

/// Format a canonical shortcut string (e.g. `"Cmd+Shift+K"`) for display on a target OS.
#[must_use]
pub fn format_shortcut_for_os(combo: &str, is_macos: bool) -> String {
    let mut rest = combo.trim();
    if rest.is_empty() {
        return String::new();
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut cmd = false;
    while let Some((mod_tok, tail)) = rest.split_once('+') {
        if mod_tok.eq_ignore_ascii_case("cmd") || mod_tok.eq_ignore_ascii_case("meta") || mod_tok.eq_ignore_ascii_case("super") {
            cmd = true;
        } else if mod_tok.eq_ignore_ascii_case("ctrl") || mod_tok.eq_ignore_ascii_case("control") {
            ctrl = true;
        } else if mod_tok.eq_ignore_ascii_case("shift") {
            shift = true;
        } else if mod_tok.eq_ignore_ascii_case("alt") || mod_tok.eq_ignore_ascii_case("opt") || mod_tok.eq_ignore_ascii_case("option") {
            alt = true;
        } else {
            break;
        }
        rest = tail;
    }
    if is_macos {
        let mut out = String::new();
        if ctrl {
            out.push('⌃');
        }
        if alt {
            out.push('⌥');
        }
        if shift {
            out.push('⇧');
        }
        if cmd {
            out.push('⌘');
        }
        out.push_str(rest);
        out
    } else {
        let mut parts: Vec<&str> = Vec::new();
        if ctrl || cmd {
            parts.push("Ctrl");
        }
        if alt {
            parts.push("Alt");
        }
        if shift {
            parts.push("Shift");
        }
        parts.push(rest);
        parts.join("+")
    }
}

/// Format a canonical shortcut string for display on the current host platform.
#[must_use]
pub fn format_shortcut_for_platform(combo: &str) -> String {
    format_shortcut_for_os(combo, cfg!(target_os = "macos"))
}

/// Format a canonical shortcut string for display on a target OS and UI locale
/// (e.g., `"Strg+K"` in German on Windows/Linux, `"⌘K"` on macOS).
#[must_use]
pub fn format_shortcut_for_os_locale(combo: &str, is_macos: bool, locale: &str) -> String {
    let formatted = format_shortcut_for_os(combo, is_macos);
    if !is_macos && crate::i18n::normalize_locale(locale) == "de" { formatted.replace("Ctrl+", "Strg+") } else { formatted }
}

/// Format a canonical shortcut string for display on the current host platform and UI locale.
#[must_use]
pub fn format_shortcut_for_platform_locale(combo: &str, locale: &str) -> String {
    format_shortcut_for_os_locale(combo, cfg!(target_os = "macos"), locale)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ShortcutRegistry, format_shortcut_for_os, normalize_shortcut_combo};

    #[test]
    fn registry_seeds_all_defaults_without_conflicts() {
        let reg = ShortcutRegistry::new();
        assert!(!reg.is_empty());
        assert_eq!(reg.active_combo("ui.palette.open"), Some("Cmd+K"));
        assert_eq!(reg.active_combo("ui.pane.cycle"), Some("F6"));
        assert_eq!(reg.active_combo("file.new"), Some("Cmd+N"));

        for binding in reg.bindings() {
            assert!(!binding.is_customized());
            if !binding.active_combo.is_empty() {
                assert_eq!(reg.find_conflict(&binding.active_combo, Some(&binding.command_id)), None);
            }
        }
    }

    #[test]
    fn shortcut_customization_conflict_reset_and_json_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        let mut reg = ShortcutRegistry::new();

        // Conflict detection on set_shortcut
        assert!(reg.set_shortcut("ui.gallery.toggle", "Cmd+K").is_err());
        assert!(reg.set_shortcut("ui.gallery.toggle", "Shift+").is_err());
        assert!(reg.set_shortcut("nonexistent.cmd", "Ctrl+P").is_err());

        reg.set_shortcut("ui.gallery.toggle", "ctrl + shift + g")?;
        assert_eq!(reg.active_combo("ui.gallery.toggle"), Some("Ctrl+Shift+G"));
        assert!(reg.get("ui.gallery.toggle").is_some_and(super::ShortcutBinding::is_customized));

        let exported = reg.export_overrides_json()?;
        let mut restored = ShortcutRegistry::new();
        let count = restored.import_overrides_json(&exported)?;
        assert_eq!(count, 1);
        assert_eq!(restored.active_combo("ui.gallery.toggle"), Some("Ctrl+Shift+G"));

        // Invalid JSON import does not mutate registry
        assert!(restored.import_overrides_json("{\"ui.gallery.toggle\":\"Cmd+K\"}").is_err());
        assert_eq!(restored.active_combo("ui.gallery.toggle"), Some("Ctrl+Shift+G"));

        restored.reset_shortcut("ui.gallery.toggle")?;
        assert_eq!(restored.active_combo("ui.gallery.toggle"), Some(""));

        // F6 and Shift+F6 pane cycling + custom binding dispatch
        assert_eq!(reg.handle_key_combo("f6").map(|m| (m.command_id, m.params)), Some((String::from("ui.pane.cycle"), json!({"reverse": false}))));
        assert_eq!(
            reg.handle_key_combo("shift+f6").map(|m| (m.command_id, m.params)),
            Some((String::from("ui.pane.cycle"), json!({"reverse": true})))
        );
        assert_eq!(reg.handle_key_combo("Ctrl+Shift+G").map(|m| m.command_id), Some(String::from("ui.gallery.toggle")));

        reg.reset_all();
        assert_eq!(reg.active_combo("ui.gallery.toggle"), Some(""));
        assert_eq!(normalize_shortcut_combo("shift+cmd+z")?, "Cmd+Shift+Z");
        Ok(())
    }

    #[test]
    fn r1_s11_05_import_overrides_json_handles_swaps_and_unknown_commands() -> Result<(), Box<dyn std::error::Error>> {
        let mut reg = ShortcutRegistry::new();

        // Direct two-way swap between built-in bindings must succeed atomically without conflict.
        let swapped = reg.import_overrides_json(r#"{"ui.palette.open":"F6","ui.pane.cycle":"Cmd+K"}"#)?;
        assert_eq!(swapped, 2);
        assert_eq!(reg.active_combo("ui.palette.open"), Some("F6"));
        assert_eq!(reg.active_combo("ui.pane.cycle"), Some("Cmd+K"));
        assert_eq!(reg.handle_key_combo("f6").map(|m| m.command_id), Some(String::from("ui.palette.open")));
        assert_eq!(reg.handle_key_combo("cmd+k").map(|m| (m.command_id, m.params)), Some((String::from("ui.pane.cycle"), json!({"reverse": false}))));
        assert_eq!(
            reg.handle_key_combo("shift+cmd+k").map(|m| (m.command_id, m.params)),
            Some((String::from("ui.pane.cycle"), json!({"reverse": true})))
        );

        // Unknown command entries must warn and skip instead of failing load, while valid entries apply.
        let with_unknown = reg.import_overrides_json(r#"{"future.unknown.action":"Ctrl+Alt+9","ui.gallery.toggle":"Ctrl+Shift+G"}"#)?;
        assert_eq!(with_unknown, 1);
        assert_eq!(reg.active_combo("ui.gallery.toggle"), Some("Ctrl+Shift+G"));
        assert_eq!(reg.active_combo("ui.palette.open"), Some("Cmd+K"));

        // Real duplicate bindings within the same overrides payload must fail atomically.
        assert!(reg.import_overrides_json(r#"{"ui.palette.open":"F6","ui.gallery.toggle":"F6"}"#).is_err());
        assert_eq!(reg.active_combo("ui.gallery.toggle"), Some("Ctrl+Shift+G"));
        Ok(())
    }

    #[test]
    fn platform_shortcut_formatting_maps_macos_glyphs_and_ctrl_on_desktop() {
        assert_eq!(format_shortcut_for_os("Cmd+K", true), "⌘K");
        assert_eq!(format_shortcut_for_os("Cmd+K", false), "Ctrl+K");
        assert_eq!(format_shortcut_for_os("Cmd+Shift+S", true), "⇧⌘S");
        assert_eq!(format_shortcut_for_os("Cmd+Shift+S", false), "Ctrl+Shift+S");
        assert_eq!(format_shortcut_for_os("Ctrl+Alt+X", true), "⌃⌥X");
        assert_eq!(format_shortcut_for_os("Cmd++", true), "⌘+");
        assert_eq!(format_shortcut_for_os("Cmd++", false), "Ctrl++");
        assert_eq!(format_shortcut_for_os("F6", false), "F6");
        assert_eq!(format_shortcut_for_os("", true), "");
    }

    #[test]
    fn r20_22_four_layer_shortcut_stack_bindings_have_zero_conflicts() {
        let reg = ShortcutRegistry::new();
        for (cmd_id, expected) in [
            ("file.save_as", "Cmd+Shift+S"),
            ("app.preferences", "Cmd+,"),
            ("window.close", "Cmd+W"),
            ("app.quit", "Cmd+Q"),
            ("edit.cut", "Cmd+X"),
            ("edit.copy", "Cmd+C"),
            ("edit.paste", "Cmd+V"),
            ("ui.navigator.toggle", "Cmd+B"),
            ("ui.family.toggle", "Cmd+Shift+L"),
            ("sheet.createData", "Cmd+Shift+T"),
            ("ui.editParams.open", "Cmd+Shift+R"),
            ("ui.changeGraphType.open", "Cmd+Shift+C"),
            ("ui.import.data.open", "Cmd+Shift+D"),
            ("table.paste", "Cmd+Shift+V"),
            ("ui.zoom.in", "Cmd+="),
            ("ui.zoom.out", "Cmd+-"),
            ("ui.zoom.fitSheet", "Cmd+0"),
            ("edit.redo", "Cmd+Shift+Z"),
            ("table.selectRow", "Shift+Space"),
            ("table.selectCol", if cfg!(target_os = "macos") { "Ctrl+Alt+Space" } else { "Ctrl+Space" }),
        ] {
            assert_eq!(reg.active_combo(cmd_id), Some(expected), "unexpected shortcut for `{cmd_id}`");
            assert_eq!(reg.find_conflict(expected, Some(cmd_id)), None, "conflict on `{cmd_id}` = `{expected}`");
        }
        // I2.1 / R36.4: Default Windows/Linux shortcuts must never format as Ctrl+Alt+<letter> (AltGr clash).
        for binding in reg.bindings() {
            let win_lin = format_shortcut_for_os(&binding.default_combo, false);
            if let Some(after) = win_lin.strip_prefix("Ctrl+Alt+") {
                let is_letter = after.len() == 1 && after.bytes().all(|b| b.is_ascii_alphabetic());
                assert!(!is_letter, "I2.1 AltGr collision on `{}` default `{}` -> `{win_lin}`", binding.command_id, binding.default_combo);
            }
        }
        // I2.2: System-reserved shortcuts must not be taken by default bindings.
        for reserved in ["Cmd+Shift+P", "Cmd+Shift+G", "Cmd+I", "Cmd+T", "Cmd+Alt+Space"] {
            assert_eq!(reg.handle_key_combo(reserved), None, "I2.2 reserved shortcut `{reserved}` must not be bound by default");
        }
        assert_eq!(format_shortcut_for_os("Cmd+,", true), "⌘,");
        assert_eq!(format_shortcut_for_os("Cmd+,", false), "Ctrl+,");
        assert_eq!(format_shortcut_for_os("Cmd+Shift+R", true), "⇧⌘R");
        assert_eq!(format_shortcut_for_os("Cmd+Shift+R", false), "Ctrl+Shift+R");
        // I2.5 / CB-162: Column selection avoids both macOS Ctrl+Space and Opt+Cmd+Space (Finder search).
        assert!(!crate::egui_shell::data_grid::shortcuts::is_column_select_space_for_os(true, true, false, false, false));
        assert!(!crate::egui_shell::data_grid::shortcuts::is_column_select_space_for_os(true, false, true, true, false));
        assert!(crate::egui_shell::data_grid::shortcuts::is_column_select_space_for_os(true, true, false, true, false));
        assert!(crate::egui_shell::data_grid::shortcuts::is_column_select_space_for_os(false, true, false, false, false));
    }

    #[test]
    fn import_overrides_json_enforces_size_and_entry_caps() {
        let mut reg = ShortcutRegistry::default();
        let oversized = format!("{{\"a\":\"{}\"}}", "x".repeat(256 * 1024 + 32));
        assert!(reg.import_overrides_json(&oversized).is_err());

        let mut many = String::from("{");
        for i in 0..1030 {
            if i > 0 {
                many.push(',');
            }
            many.push_str(&format!("\"unknown.cmd.{i}\":\"Cmd+Shift+F1\""));
        }
        many.push('}');
        assert!(reg.import_overrides_json(&many).is_err());
    }

    #[test]
    fn shortcut_registry_revision_tracks_mutations_without_affecting_equality_or_serde() -> Result<(), Box<dyn std::error::Error>> {
        let baseline = ShortcutRegistry::new();
        let mut reg = ShortcutRegistry::new();
        assert_eq!(reg.revision(), 0);

        // Failed mutations must not bump revision.
        assert!(reg.set_shortcut("nonexistent.cmd", "Ctrl+P").is_err());
        assert_eq!(reg.revision(), 0);
        assert!(reg.import_overrides_json("{\"ui.gallery.toggle\":\"Cmd+K\"}").is_err());
        assert_eq!(reg.revision(), 0);

        reg.set_shortcut("ui.gallery.toggle", "Ctrl+Shift+G")?;
        let rev_after_set = reg.revision();
        assert!(rev_after_set > 0);

        reg.reset_shortcut("ui.gallery.toggle")?;
        let rev_after_reset = reg.revision();
        assert!(rev_after_reset > rev_after_set);
        assert_eq!(reg, baseline, "PartialEq must ignore monotonic revision counter");

        let serialized = serde_json::to_value(&reg)?;
        assert!(serialized.get("revision").is_none(), "revision must remain #[serde(skip)]");

        let _ = reg.import_overrides_json(r#"{"ui.gallery.toggle":"Ctrl+Shift+G"}"#)?;
        let rev_after_import = reg.revision();
        assert!(rev_after_import > rev_after_reset);

        reg.reset_all();
        assert!(reg.revision() > rev_after_import);
        assert_eq!(reg, baseline);
        Ok(())
    }
}
