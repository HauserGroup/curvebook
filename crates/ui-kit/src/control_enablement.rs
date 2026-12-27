//! Conditional enablement result attached to modal controls, tabs, and action buttons.

use serde::{Deserialize, Serialize};

/// Conditional enablement result attached to modal controls, tabs, and action buttons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlEnablement {
    pub enabled: bool,
    pub disabled_reason: Option<String>,
}

impl ControlEnablement {
    /// Construct an enabled predicate state.
    #[must_use]
    pub const fn enabled() -> Self {
        Self { enabled: true, disabled_reason: None }
    }

    /// Construct a disabled/grayed predicate state with a non-empty user-facing rationale.
    #[must_use]
    pub fn disabled(reason: impl Into<String>) -> Self {
        Self { enabled: false, disabled_reason: Some(reason.into()) }
    }
}
