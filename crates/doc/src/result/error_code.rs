//! Structured error categories and machine-readable error codes shared across document, engine, format, and UI layers.

use std::fmt;

/// High-level grouping for structured [`ErrorCode`] diagnostics across L1/L2 crates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCategory {
    /// Caller-supplied parameter, coordinate, or domain validation failure.
    Input,
    /// Document state conflict (missing sheet, duplicate ID, frozen sheet, or dependency cycle).
    State,
    /// Archive, schema version, or import file-format parsing failure.
    Format,
    /// Operating-system filesystem or stream I/O failure.
    Io,
    /// Security, sandbox, or resource-budget policy rejection.
    Policy,
    /// Statistical, regression, or numerical solver failure (non-convergence, singular design, or insufficient observations).
    Compute,
    /// Unexpected internal invariant failure or caught panic boundary diagnostic.
    Internal,
}

impl ErrorCategory {
    /// Complete ordered list of all canonical [`ErrorCategory`] variants.
    pub const ALL: [Self; 7] = [Self::Input, Self::State, Self::Format, Self::Io, Self::Policy, Self::Compute, Self::Internal];

    /// Canonical `snake_case` identifier for this error category.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::State => "state",
            Self::Format => "format",
            Self::Io => "io",
            Self::Policy => "policy",
            Self::Compute => "compute",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Stable machine-readable error code for structured diagnostics across document, engine, format, and UI layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// Invalid parameter value, malformed expression, out-of-bounds cell coordinate, or incompatible table archetype (`"bad_input"`).
    BadInput,
    /// Target sheet, column, checkpoint, or resource identifier does not exist (`"not_found"`).
    NotFound,
    /// Attempted to create a sheet or entity whose identifier is already in use (`"already_exists"`).
    AlreadyExists,
    /// Concurrent or mutually exclusive state conflict (`"conflict"`).
    Conflict,
    /// Edit attempted on a [`crate::DataSheet`] locked with `frozen == true` (`"frozen_sheet"`).
    FrozenSheet,
    /// Directed cycle detected in formula, constant-hook, or linked-data dependencies (`"cycle_detected"`).
    CycleDetected,
    /// Unrecognized or unsupported external file container or variant (`"unsupported_format"`).
    UnsupportedFormat,
    /// Persisted schema version is newer than this release supports (refusing destructive downgrade/overwrite; `"unsupported_version"`).
    UnsupportedVersion,
    /// Malformed archive, checksum mismatch, or corrupt serialized payload (`"corrupt_data"`).
    CorruptData,
    /// Filesystem read, atomic write, or subprocess I/O error (`"io_error"`).
    IoError,
    /// Archive entry or caller path attempted directory traversal (`..` or absolute escape; `"path_escape"`).
    PathEscape,
    /// Dimension, cell count, archive entry count, decompression size, or timeout exceeded configured safety limits (`"resource_limit"`).
    ResourceLimit,
    /// Iterative numerical, statistical, or nonlinear regression solver failed to converge or encountered a singular system (`"solver_failed"`).
    SolverFailed,
    /// Too few active observations, events, or degrees of freedom for the requested statistical or regression model (`"insufficient_data"`).
    InsufficientData,
    /// Long-running computation or user workflow was explicitly cancelled (`"cancelled"`).
    Cancelled,
    /// Caught panic converted into a structured error at the `guard.rs` defence-in-depth boundary (`"internal_panic"`).
    InternalPanic,
    /// Fallback code for unclassified internal failures or unrecognized legacy error strings (`"internal_error"`).
    InternalError,
}

impl ErrorCode {
    /// Complete ordered list of all canonical [`ErrorCode`] variants.
    pub const ALL: [Self; 17] = [
        Self::BadInput,
        Self::NotFound,
        Self::AlreadyExists,
        Self::Conflict,
        Self::FrozenSheet,
        Self::CycleDetected,
        Self::UnsupportedFormat,
        Self::UnsupportedVersion,
        Self::CorruptData,
        Self::IoError,
        Self::PathEscape,
        Self::ResourceLimit,
        Self::SolverFailed,
        Self::InsufficientData,
        Self::Cancelled,
        Self::InternalPanic,
        Self::InternalError,
    ];

    /// Canonical stable `snake_case` identifier for this error code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BadInput => "bad_input",
            Self::NotFound => "not_found",
            Self::AlreadyExists => "already_exists",
            Self::Conflict => "conflict",
            Self::FrozenSheet => "frozen_sheet",
            Self::CycleDetected => "cycle_detected",
            Self::UnsupportedFormat => "unsupported_format",
            Self::UnsupportedVersion => "unsupported_version",
            Self::CorruptData => "corrupt_data",
            Self::IoError => "io_error",
            Self::PathEscape => "path_escape",
            Self::ResourceLimit => "resource_limit",
            Self::SolverFailed => "solver_failed",
            Self::InsufficientData => "insufficient_data",
            Self::Cancelled => "cancelled",
            Self::InternalPanic => "internal_panic",
            Self::InternalError => "internal_error",
        }
    }

    /// Coarse [`ErrorCategory`] classification for this error code.
    #[must_use]
    pub const fn category(self) -> ErrorCategory {
        match self {
            Self::BadInput => ErrorCategory::Input,
            Self::NotFound | Self::AlreadyExists | Self::Conflict | Self::FrozenSheet | Self::CycleDetected => ErrorCategory::State,
            Self::UnsupportedFormat | Self::UnsupportedVersion | Self::CorruptData => ErrorCategory::Format,
            Self::IoError => ErrorCategory::Io,
            Self::PathEscape | Self::ResourceLimit => ErrorCategory::Policy,
            Self::SolverFailed | Self::InsufficientData | Self::Cancelled => ErrorCategory::Compute,
            Self::InternalPanic | Self::InternalError => ErrorCategory::Internal,
        }
    }

    /// Parse a canonical `snake_case` code or known legacy alias, mapping unknown legacy strings to
    /// [`Self::InternalError`] so historical snapshots remain readable.
    #[must_use]
    pub fn from_code_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bad_input" | "invalid_input" | "validation_error" => Self::BadInput,
            "not_found" | "missing_source" | "sheet_not_found" => Self::NotFound,
            "already_exists" | "duplicate_id" => Self::AlreadyExists,
            "conflict" => Self::Conflict,
            "frozen_sheet" | "frozen" => Self::FrozenSheet,
            "cycle_detected" | "cycle" => Self::CycleDetected,
            "unsupported_format" => Self::UnsupportedFormat,
            "unsupported_version" => Self::UnsupportedVersion,
            "corrupt_data" | "corrupt" => Self::CorruptData,
            "io_error" | "io" => Self::IoError,
            "path_escape" => Self::PathEscape,
            "resource_limit" => Self::ResourceLimit,
            "solver_failed" | "analysis_error" => Self::SolverFailed,
            "insufficient_data" => Self::InsufficientData,
            "cancelled" | "canceled" => Self::Cancelled,
            "internal_panic" | "panic" => Self::InternalPanic,
            _ => Self::InternalError,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl serde::Serialize for ErrorCode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for ErrorCode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ErrorCodeVisitor;
        impl serde::de::Visitor<'_> for ErrorCodeVisitor {
            type Value = ErrorCode;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a snake_case error code string")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(ErrorCode::from_code_str(value))
            }
        }
        deserializer.deserialize_str(ErrorCodeVisitor)
    }
}
