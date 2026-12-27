//! Structural importance tier for a UI action (`docs/interface-design.md` I4.1–I4.2).

/// Structural importance tier for a UI action (`docs/interface-design.md` I4.1–I4.2).
/// Toolbars drop `Overflow` -> `"⋯"` first, then `Secondary`, keeping `Primary` last.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActionRank {
    /// Main action on a surface (at most one per panel or modal dialog).
    Primary,
    /// Core contextual action kept visible while horizontal room permits.
    Secondary,
    /// Lower-frequency action that moves first into `"⋯"`, menus, or the Command Palette.
    Overflow,
}

impl ActionRank {
    /// Higher weight means higher retention priority when horizontal space shrinks.
    #[must_use]
    pub const fn retention_priority(self) -> u8 {
        match self {
            Self::Primary => 2,
            Self::Secondary => 1,
            Self::Overflow => 0,
        }
    }

    /// Returns `true` when this rank marks a surface's single primary action.
    #[must_use]
    pub const fn is_primary(self) -> bool {
        matches!(self, Self::Primary)
    }
}
