//! Structured per-window status notices and bounded notice history constants (`R10.58`).

use serde::{Deserialize, Serialize};

/// Maximum number of recent status notices retained in [`super::CanvasDialogState::recent_status_notices`].
pub const MAX_RECENT_NOTICES: usize = 8;

static NEXT_NOTICE_EVENT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Allocate a strictly monotonic event ID for a newly published status notice (`R10.58`).
#[must_use]
pub fn next_notice_event_id() -> u64 {
    NEXT_NOTICE_EVENT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Severity of a per-window desktop or shell notice, set where the notice is created (`R10.58`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeSeverity {
    /// Clean summary or confirmation (e.g. `.pzfx`/`.prism` export with zero warnings).
    Info,
    /// Non-blocking warning (e.g. figure or `.pzfx`/`.prism` export with warnings).
    Warning,
    /// Blocking failure or error (e.g. failed save, failed analysis, validation/command error).
    Error,
}

/// Retry-clearing key attached to a [`StatusNotice`] so a subsequent successful retry clears
/// only the specific failure it resolved while unrelated successes leave the notice in place (`R10.58`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "key", rename_all = "snake_case")]
pub enum NoticeKey {
    /// Analysis failure tied to a specific result sheet ID.
    AnalysisSheet(String),
    /// Crash-recovery journal / lease failure.
    RecoveryJournal,
    /// Figure export warning or failure.
    FigureExport,
    /// Named host or shell operation (e.g. `"project.save"`, `"ui.export.allTablesCsv"`, `"clipboard"`, `"file.drop"`).
    Operation(String),
    /// External browser URL launch fallback.
    ExternalUrl(String),
}

/// Canonical retry-clearing key for a host or engine command ID (`R10.58`).
#[must_use]
pub fn notice_key_for_command(command_id: &str) -> NoticeKey {
    if crate::is_figure_export_command(command_id) {
        return NoticeKey::FigureExport;
    }
    match command_id {
        "project.save" | "file.save" | "file.save_as" | "file.saveAs" | "project.saveAs" => NoticeKey::Operation(String::from("project.save")),
        "project.exportPzfx" | "project.exportPrism" => NoticeKey::Operation(String::from("project.export_interchange")),
        "project.open" | "file.open" => NoticeKey::Operation(String::from("project.open")),
        "project.saveTemplate" | "file.save_template" => NoticeKey::Operation(String::from("project.saveTemplate")),
        "edit.copy" | "edit.cut" | "edit.paste" => NoticeKey::Operation(String::from("clipboard")),
        other => NoticeKey::Operation(other.to_owned()),
    }
}

/// Structured per-window status notice (`R10.58`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusNotice {
    /// Strictly monotonic event ID distinguishing repeated publications of identical text.
    pub event_id: u64,
    /// Severity set where the notice is created (never guessed from message prefix).
    pub severity: NoticeSeverity,
    /// Primary user-facing message.
    pub message: String,
    /// Optional actionable recovery / remediation text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remediation: Option<String>,
    /// Optional key identifying the operation or result sheet whose failure this notice reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<NoticeKey>,
    /// Whether the user copied this notice event (preserved across repaints and window switches).
    #[serde(skip)]
    pub copied: bool,
    /// Whether this notice event has already been announced via AccessKit live region.
    #[serde(skip)]
    pub announced: bool,
}

impl StatusNotice {
    /// Construct a new notice with a fresh monotonic `event_id` and normalized remediation.
    #[must_use]
    pub fn new(severity: NoticeSeverity, message: String, remediation: Option<String>, key: Option<NoticeKey>) -> Self {
        let remediation = remediation.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        });
        Self { event_id: next_notice_event_id(), severity, message, remediation, key, copied: false, announced: false }
    }

    /// Plain-text payload copied by the Copy action and announced by AccessKit (message + recovery text).
    #[must_use]
    pub fn copy_text(&self) -> String {
        match self.remediation.as_deref() {
            Some(rem) => format!("{}\n{rem}", self.message),
            None => self.message.clone(),
        }
    }
}
