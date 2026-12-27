//! Platform- and locale-aware formatting for canonical keyboard shortcut strings.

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
    if !is_macos && curvebook_i18n::normalize_locale(locale) == "de" { formatted.replace("Ctrl+", "Strg+") } else { formatted }
}

/// Format a canonical shortcut string for display on the current host platform and UI locale.
#[must_use]
pub fn format_shortcut_for_platform_locale(combo: &str, locale: &str) -> String {
    format_shortcut_for_os_locale(combo, cfg!(target_os = "macos"), locale)
}
