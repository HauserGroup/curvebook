//! Structured errors for `curvebook-ui-os`.

use std::fmt;

/// Structured error type returned by OS clipboard, pasteboard, print-spooler, and
/// external launcher operations.
#[derive(Debug)]
pub enum UiOsError {
    /// Host or staging filesystem I/O failure with operation context.
    Io { context: String, source: std::io::Error },
    /// Platform clipboard or pasteboard read/write failure.
    Clipboard(String),
    /// Platform print dialog, preview staging, or spooler failure.
    Print(String),
    /// Platform external URL validation or browser launch failure.
    Launcher(String),
}

impl UiOsError {
    /// Construct an I/O error with descriptive operation context.
    #[must_use]
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io { context: context.into(), source }
    }
}

impl fmt::Display for UiOsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::Clipboard(msg) | Self::Print(msg) | Self::Launcher(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for UiOsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Clipboard(_) | Self::Print(_) | Self::Launcher(_) => None,
        }
    }
}

impl From<UiOsError> for String {
    fn from(value: UiOsError) -> Self {
        value.to_string()
    }
}
