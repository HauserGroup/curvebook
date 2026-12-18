//! Structured errors for `curvebook-ui-egui`.

use std::fmt;

use curvebook_engine::EngineError;
use curvebook_format::FormatError;

/// Structured error type returned by UI shell, interaction, dialog, clipboard, and
/// virtual-workspace operations.
#[derive(Debug)]
pub enum UiError {
    /// Engine command execution failure, preserving structured [`EngineError`] metadata.
    Engine(EngineError),
    /// Archive, serialization, or interchange failure from `curvebook-format`.
    Format(FormatError),
    /// Host or staging filesystem I/O failure with operation context.
    Io { context: String, source: std::io::Error },
    /// Platform clipboard or pasteboard read/write failure.
    Clipboard(String),
    /// In-memory virtual workspace validation, limit, or archive error.
    VirtualWorkspace(FormatError),
    /// Invalid parameter, input value, or command option.
    InvalidParam(String),
    /// Requested sheet, dialog, target, or resource was not found.
    NotFound(String),
    /// Action blocked by an active modal dialog or guard condition.
    DialogBlocked(String),
    /// JSON serialization or deserialization failure.
    Serialization(serde_json::Error),
}

impl UiError {
    /// Construct an I/O error with descriptive operation context.
    #[must_use]
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io { context: context.into(), source }
    }
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Engine(err) => fmt::Display::fmt(err, f),
            Self::Format(err) | Self::VirtualWorkspace(err) => fmt::Display::fmt(err, f),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::Clipboard(msg) | Self::InvalidParam(msg) | Self::NotFound(msg) | Self::DialogBlocked(msg) => f.write_str(msg),
            Self::Serialization(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for UiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Engine(err) => Some(err),
            Self::Format(err) | Self::VirtualWorkspace(err) => Some(err),
            Self::Io { source, .. } => Some(source),
            Self::Serialization(err) => Some(err),
            Self::Clipboard(_) | Self::InvalidParam(_) | Self::NotFound(_) | Self::DialogBlocked(_) => None,
        }
    }
}

impl From<EngineError> for UiError {
    fn from(value: EngineError) -> Self {
        Self::Engine(value)
    }
}

impl From<FormatError> for UiError {
    fn from(value: FormatError) -> Self {
        Self::Format(value)
    }
}

impl From<serde_json::Error> for UiError {
    fn from(value: serde_json::Error) -> Self {
        Self::Serialization(value)
    }
}

impl From<curvebook_ui_os::UiOsError> for UiError {
    fn from(value: curvebook_ui_os::UiOsError) -> Self {
        match value {
            curvebook_ui_os::UiOsError::Io { context, source } => Self::Io { context, source },
            curvebook_ui_os::UiOsError::Clipboard(msg) => Self::Clipboard(msg),
            curvebook_ui_os::UiOsError::Print(msg) | curvebook_ui_os::UiOsError::Launcher(msg) => Self::InvalidParam(msg),
        }
    }
}

impl From<UiError> for String {
    fn from(value: UiError) -> Self {
        value.to_string()
    }
}
