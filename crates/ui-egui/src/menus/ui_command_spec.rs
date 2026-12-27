//! Types behind the front-end command table in `ui_commands.rs`; both files are copied into
//! `crates/mcp/src/ui_catalog.rs` by `cargo xtask ui-commands`.

pub use curvebook_ui_kit::ActionRank;

/// Whether a front-end `UI_COMMANDS` action is reachable headlessly via CLI / MCP
/// (`curvebook_engine::cmd::registry()`), and why if not.
///
/// Verified by `crates/mcp` tests: every command ID listed in [`Self::Engine`] or
/// [`Self::Partial`] must be registered in `curvebook_engine::cmd::registry()`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum HeadlessReach {
    /// Fully reachable headlessly via the listed engine command ID(s) in `cmd::registry()`
    /// (the UI command is a dialog launcher, menu shortcut, or thin front-end wrapper).
    Engine(&'static [&'static str]),
    /// Partially reachable headlessly: the listed engine command(s) cover the core document or
    /// export primitives, while the UI command adds front-end orchestration or OS integration.
    Partial(&'static [&'static str]),
    /// Not reachable headlessly because the action operates strictly on window, viewport, focus,
    /// layout-chrome, or interactive UI-only state.
    NeedsWindow,
    /// Not reachable headlessly because the action requires an OS service (system clipboard,
    /// native print spooler/dialog, or default web browser).
    NeedsOsService,
    /// Not reachable headlessly yet: candidate capability to expose in `curvebook_engine::cmd`.
    EngineGap,
}

impl HeadlessReach {
    /// Short machine-readable reachability status (`"yes"`, `"partial"`, or `"no"`).
    #[must_use]
    pub const fn status(self) -> &'static str {
        match self {
            Self::Engine(_) => "yes",
            Self::Partial(_) => "partial",
            Self::NeedsWindow | Self::NeedsOsService | Self::EngineGap => "no",
        }
    }

    /// Machine-readable reason when [`Self::status`] is `"no"` (`None` for `"yes"` and `"partial"`).
    #[must_use]
    pub const fn no_reason(self) -> Option<&'static str> {
        match self {
            Self::Engine(_) | Self::Partial(_) => None,
            Self::NeedsWindow => Some("needs_window"),
            Self::NeedsOsService => Some("needs_os_service"),
            Self::EngineGap => Some("engine_gap"),
        }
    }

    /// Backing `cmd::registry()` engine command ID(s), or an empty slice when none exist.
    #[must_use]
    pub const fn engine_commands(self) -> &'static [&'static str] {
        match self {
            Self::Engine(ids) | Self::Partial(ids) => ids,
            Self::NeedsWindow | Self::NeedsOsService | Self::EngineGap => &[],
        }
    }
}

/// Declarative metadata for a front-end UI command.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UiCommandSpec {
    /// Stable command id (`ui.*`, `app.*`, or an aliased engine id).
    pub id: &'static str,
    /// English menu and palette label.
    pub label: &'static str,
    /// Default shortcut combination, or empty when none is assigned.
    pub shortcut: &'static str,
    /// JSON sketch of the accepted parameters.
    pub params_doc: &'static str,
    /// One-line description for the palette and command discovery.
    pub summary: &'static str,
    /// Plain-language explanation shown in extended tooltips.
    pub beginner: &'static str,
    /// Importance tier used when a toolbar runs out of room.
    pub rank: ActionRank,
    /// How the same work is reached without a window.
    pub headless: HeadlessReach,
}
