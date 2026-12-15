//! Status-bar notice history tooltip and copy formatting helpers.

use std::collections::VecDeque;
use std::fmt::Write as _;

/// Maximum number of recent notice lines listed directly in the hover tooltip before `+N more`.
pub const MAX_TOOLTIP_HISTORY_LINES: usize = 6;

/// Format the status-banner hover tooltip (and AccessKit description): active banner + optional
/// remediation, plus a compact `Recent notices:` bullet list when `recent_notices.len() > 1`.
#[must_use]
pub fn format_notice_history_tooltip(active_banner: &str, remediation: Option<&str>, recent_notices: &VecDeque<String>) -> String {
    let mut out = String::from(active_banner);
    if let Some(rem) = remediation.map(str::trim).filter(|t| !t.is_empty()) {
        out.push('\n');
        out.push_str(rem);
    }
    if recent_notices.len() > 1 {
        out.push_str("\n\nRecent notices:");
        for entry in recent_notices.iter().rev().take(MAX_TOOLTIP_HISTORY_LINES) {
            out.push_str("\n• ");
            out.push_str(entry);
        }
        if let Some(overflow) = recent_notices.len().checked_sub(MAX_TOOLTIP_HISTORY_LINES)
            && overflow > 0
        {
            let _ = write!(out, "\n+{overflow} more");
        }
    }
    out
}

/// Format all retained recent notices (most recent first) for the `Copy recent notices` menu item.
#[must_use]
pub fn format_recent_notices_copy_text(active_banner: &str, remediation: Option<&str>, recent_notices: &VecDeque<String>) -> String {
    if recent_notices.is_empty() {
        return format_notice_history_tooltip(active_banner, remediation, recent_notices);
    }
    let mut out = String::new();
    for (idx, entry) in recent_notices.iter().rev().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str("• ");
        out.push_str(entry);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::{MAX_TOOLTIP_HISTORY_LINES, format_notice_history_tooltip, format_recent_notices_copy_text};
    use crate::dialogs_canvas::{CanvasDialogState, MAX_RECENT_NOTICES};

    #[test]
    fn push_status_notice_deduplicates_consecutive_and_caps_at_eight() {
        let mut state = CanvasDialogState::default();
        state.push_status_notice(String::from("   "));
        assert!(state.recent_status_notices.is_empty());

        state.push_status_notice(String::from("First notice"));
        state.push_status_notice(String::from("First notice"));
        state.push_status_notice(String::from("  First notice  "));
        assert_eq!(state.recent_status_notices.len(), 1);

        // Non-consecutive duplicate is preserved as a new event.
        state.push_status_notice(String::from("Second notice"));
        state.push_status_notice(String::from("First notice"));
        assert_eq!(state.recent_status_notices.iter().map(String::as_str).collect::<Vec<_>>(), vec!["First notice", "Second notice", "First notice"]);

        // Exceeding MAX_RECENT_NOTICES trims oldest entries.
        let mut bounded = CanvasDialogState::default();
        for idx in 1..=12 {
            bounded.push_status_notice(format!("Notice {idx}"));
        }
        assert_eq!(bounded.recent_status_notices.len(), MAX_RECENT_NOTICES);
        assert_eq!(bounded.recent_status_notices.front().map(String::as_str), Some("Notice 5"));
        assert_eq!(bounded.recent_status_notices.back().map(String::as_str), Some("Notice 12"));
    }

    #[test]
    fn format_notice_history_tooltip_omits_history_for_single_notice_and_truncates_over_six() {
        let mut single = VecDeque::new();
        single.push_back(String::from("Saved project"));
        assert_eq!(format_notice_history_tooltip("Saved project", Some("Check permissions."), &single), "Saved project\nCheck permissions.");

        let mut eight = VecDeque::new();
        for idx in 1..=8 {
            eight.push_back(format!("Notice {idx}"));
        }
        let tip = format_notice_history_tooltip("Notice 8", Some("Retry save."), &eight);
        assert!(tip.starts_with("Notice 8\nRetry save.\n\nRecent notices:"));
        for idx in (8 - MAX_TOOLTIP_HISTORY_LINES + 1)..=8 {
            assert!(tip.contains(&format!("\n• Notice {idx}")), "missing Notice {idx} in:\n{tip}");
        }
        assert!(!tip.contains("• Notice 2"), "should omit older entries beyond cap:\n{tip}");
        assert!(tip.ends_with("\n+2 more"), "expected +2 more suffix:\n{tip}");

        let copied = format_recent_notices_copy_text("Notice 8", None, &eight);
        assert!(copied.contains("• Notice 8"));
        assert!(copied.contains("• Notice 1"));
    }
}
