//! Structured errors for the native desktop host runtime, file operations, sessions,
//! and crash-recovery journals.

use std::fmt;
use std::path::PathBuf;

use curvebook_engine::EngineError;
use curvebook_format::FormatError;
use curvebook_ui_egui::UiError;

use super::types::DesktopWindowId;

/// Structured error type returned by desktop host session, file-op, recovery, and event-loop
/// operations.
#[derive(Debug)]
pub enum DesktopHostError {
    /// Engine command execution failure, preserving structured [`EngineError`] metadata.
    Engine(EngineError),
    /// Archive, serialization, or interchange failure from `curvebook-format`.
    Format(FormatError),
    /// Filesystem or OS I/O failure with operation context.
    Io { context: String, source: std::io::Error },
    /// External path-policy or confined-directory rejection.
    PathPolicy(String),
    /// Crash-recovery journal lease, replay, checkpoint, or directory error.
    RecoveryJournal(String),
    /// Action blocked by an active modal dialog or host policy guard.
    DialogBlocked(&'static str),
    /// Operation referenced a [`DesktopWindowId`] that is not open in the runtime.
    UnknownWindow(DesktopWindowId),
    /// Dropped or opened path has an unsupported extension or directory layout.
    UnsupportedFile { path: PathBuf, reason: String },
    /// JSONL event-script parsing or dispatch failure on a specific 1-based line.
    EventScript { line: usize, message: String },
    /// Invalid input, configuration, clipboard/control-plane error, or unsupported action.
    InvalidInput(String),
}

impl DesktopHostError {
    /// Construct an I/O error with descriptive operation context.
    #[must_use]
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io { context: context.into(), source }
    }

    /// Wrap a [`FormatError`] with a file-path action prefix while preserving its typed
    /// [`EngineError`] code, details, retryability, and remediation hint.
    #[must_use]
    pub fn format_context(action: &str, path: &std::path::Path, err: FormatError) -> Self {
        let inner = EngineError::from(err).into_inner();
        let mut rebuilt = EngineError::with_code(inner.code, format!("failed to {action} `{}`: {}", path.display(), inner.message()))
            .with_retryable(inner.retryable);
        if let Some(remediation) = inner.remediation {
            rebuilt = rebuilt.with_remediation(remediation);
        }
        if let Some(details) = inner.details {
            rebuilt = rebuilt.with_details(details);
        }
        Self::Engine(rebuilt)
    }

    /// Actionable remediation hint for user-facing error surfaces, if available.
    #[must_use]
    pub fn remediation(&self) -> Option<String> {
        match self {
            Self::Engine(err) => err.remediation.clone(),
            Self::Format(err) => EngineError::from(err.clone()).remediation.clone(),
            _ => None,
        }
    }
}

impl fmt::Display for DesktopHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Engine(err) => fmt::Display::fmt(err, f),
            Self::Format(err) => fmt::Display::fmt(err, f),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::PathPolicy(msg) | Self::RecoveryJournal(msg) | Self::InvalidInput(msg) => f.write_str(msg),
            Self::DialogBlocked(msg) => f.write_str(msg),
            Self::UnknownWindow(id) => write!(f, "unknown desktop window `{id}`"),
            Self::UnsupportedFile { path, reason } => {
                let path_str = path.display().to_string();
                if reason.contains(&path_str) { f.write_str(reason) } else { write!(f, "unsupported file `{path_str}`: {reason}") }
            }
            Self::EventScript { line, message } => write!(f, "event script error on line {line}: {message}"),
        }
    }
}

impl std::error::Error for DesktopHostError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Engine(err) => Some(err),
            Self::Format(err) => Some(err),
            Self::Io { source, .. } => Some(source),
            Self::PathPolicy(_)
            | Self::RecoveryJournal(_)
            | Self::DialogBlocked(_)
            | Self::UnknownWindow(_)
            | Self::UnsupportedFile { .. }
            | Self::EventScript { .. }
            | Self::InvalidInput(_) => None,
        }
    }
}

impl From<EngineError> for DesktopHostError {
    fn from(value: EngineError) -> Self {
        Self::Engine(value)
    }
}

impl From<FormatError> for DesktopHostError {
    fn from(value: FormatError) -> Self {
        Self::Format(value)
    }
}

impl From<UiError> for DesktopHostError {
    fn from(value: UiError) -> Self {
        match value {
            UiError::Engine(err) => Self::Engine(err),
            UiError::Format(err) => Self::Format(err),
            UiError::Io { context, source } => Self::Io { context, source },
            other => Self::InvalidInput(other.to_string()),
        }
    }
}

impl From<DesktopHostError> for String {
    fn from(value: DesktopHostError) -> Self {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::path::PathBuf;

    use super::DesktopHostError;
    use crate::desktop_host::DesktopWindowId;

    #[test]
    fn desktop_host_error_display_source_and_conversions() {
        let engine_err = curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::NotFound, "missing sheet");
        let wrapped = DesktopHostError::from(engine_err);
        assert!(wrapped.source().is_some());
        assert!(wrapped.to_string().contains("missing sheet"));

        let from_ui = DesktopHostError::from(curvebook_ui_egui::UiError::from(curvebook_engine::EngineError::with_code(
            curvebook_doc::ErrorCode::BadInput,
            "invalid arg",
        )));
        assert!(matches!(from_ui, DesktopHostError::Engine(_)));
        assert!(from_ui.source().is_some());

        let unknown = DesktopHostError::UnknownWindow(DesktopWindowId(7));
        assert_eq!(String::from(unknown), "unknown desktop window `win-7`");

        let unsupported = DesktopHostError::UnsupportedFile { path: PathBuf::from("notes.json"), reason: String::from("bad ext") };
        assert_eq!(unsupported.to_string(), "unsupported file `notes.json`: bad ext");

        let script = DesktopHostError::EventScript { line: 4, message: String::from("unexpected EOF") };
        assert_eq!(script.to_string(), "event script error on line 4: unexpected EOF");

        let newer = DesktopHostError::format_context(
            "open",
            std::path::Path::new("future.curvebook"),
            curvebook_format::FormatError::UnsupportedSchemaVersion { version: 99, max_supported: 16 },
        );
        assert!(newer.to_string().contains("failed to open `future.curvebook`: unsupported schema version 99"));
        assert_eq!(
            newer.remediation().as_deref(),
            Some(
                "This file uses schema v99 (this version of CurveBook supports up to v16). Visit https://curvebook.org to find the newest version for your platform."
            )
        );
    }
}
