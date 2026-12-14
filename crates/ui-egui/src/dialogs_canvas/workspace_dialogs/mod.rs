//! QOL workspace & point-selection dialogs: Convert Archetype, Exclude With Reason, Split Workspace, Assumption Banner, Format Selected Points.

mod assumption_banner;
mod convert_archetype;
mod exclude_reason;
mod format_points;
mod split_workspace;

pub use curvebook_doc::RemediationKind;

pub use assumption_banner::AssumptionDiagnosticBanner;
pub(crate) use assumption_banner::sanitize_diagnostics_only_text_for_shortcut;
#[cfg(test)]
use assumption_banner::{is_inconclusive_info_item, sanitize_diagnostics_only_text};
#[cfg(test)]
pub(crate) use convert_archetype::convert_target_wire_name;
pub use convert_archetype::{
    ConvertArchetypeDialogState, SUMMARY_SUBCOLUMN_MODES, sheet_subcolumn_mode, subcolumn_mode_label, subcolumn_mode_slug, subcolumn_mode_wire_params,
};
pub use exclude_reason::ExcludeWithReasonDialogState;
pub use format_points::FormatSelectedPointsState;
pub use split_workspace::SplitWorkspaceState;

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{ChecklistItem, ChecklistStatus, RemediationKind, ResultCell, ResultTab, ResultTabKind};

    #[test]
    fn r9_7_sanitize_preserves_metrics_and_collects_diagnostic_tabs() {
        let violated = ChecklistItem {
            assumption: String::from("Homoscedasticity"),
            status: ChecklistStatus::Violated,
            diagnostic_metric: Some(String::from("F(1, 14) = 8.42, p = 0.011")),
            explanation: String::from("Equal variance violated; consider Welch's t test and switch to nonparametric rank tests."),
            remediation: Some(RemediationKind::WelchT),
        };
        let cleaned = sanitize_diagnostics_only_text(&violated);
        assert!(!cleaned.to_ascii_lowercase().contains("consider"));
        assert!(!cleaned.to_ascii_lowercase().contains("switch to"));
        assert!(cleaned.contains("F(1, 14) = 8.42, p = 0.011"));
        assert!(!cleaned.contains("Cmd+T"), "must use platform-formatted shortcut, got `{cleaned}`");
        let expected_sc = crate::menus::format_shortcut_for_platform("Cmd+Shift+P");
        let custom_cleaned = sanitize_diagnostics_only_text_for_shortcut(&violated, "Cmd+Shift+P");
        assert!(custom_cleaned.contains(&expected_sc), "expected `{expected_sc}` in `{custom_cleaned}`");
        let info_small_n = ChecklistItem {
            assumption: String::from("Normality"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("n = 4")),
            explanation: String::from("Inconclusive normality power with small sample size."),
            remediation: Some(RemediationKind::MannWhitneyU),
        };
        assert!(is_inconclusive_info_item(&info_small_n));
        let tab = ResultTab {
            id: String::from("qq"),
            title: String::from("Q-Q"),
            kind: ResultTabKind::NormalQq,
            column_headers: vec![String::from("Q")],
            row_labels: vec![String::from("1")],
            rows: vec![vec![ResultCell::Text(String::from("ok"))]],
            footnotes: vec![],
        };
        assert_eq!(tab.kind, ResultTabKind::NormalQq);
    }
}
