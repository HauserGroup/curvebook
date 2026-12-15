//! Configurable swap-chain present mode and frame-latency resolution for `wgpu` surfaces.
//!
//! Supports CLI flags (`--present-mode`, `--frame-latency`) overriding environment variables
//! (`CURVEBOOK_PRESENT_MODE`, `CURVEBOOK_FRAME_LATENCY`), falling back to
//! [`eframe::egui_wgpu::SurfaceConfig::LOW_LATENCY`] when unset.

use eframe::egui_wgpu::{SurfaceConfig, wgpu};

/// Environment variable overriding the swap-chain present mode (`fifo`, `autovsync`, `novsync`).
pub const ENV_PRESENT_MODE: &str = "CURVEBOOK_PRESENT_MODE";

/// Environment variable overriding the desired maximum queued frame latency (`1..=3`).
pub const ENV_FRAME_LATENCY: &str = "CURVEBOOK_FRAME_LATENCY";

/// Minimum supported swap-chain frame latency.
pub const MIN_FRAME_LATENCY: u8 = 1;

/// Maximum supported swap-chain frame latency.
pub const MAX_FRAME_LATENCY: u8 = 3;

/// User-selectable swap-chain present mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentModeChoice {
    /// Strict VSync (`wgpu::PresentMode::Fifo`).
    Fifo,
    /// Automatic VSync (`wgpu::PresentMode::AutoVsync`).
    AutoVsync,
    /// Uncapped / no VSync (`wgpu::PresentMode::AutoNoVsync`).
    NoVsync,
}

impl PresentModeChoice {
    /// Parse a present mode name case-insensitively (`fifo`, `autovsync`, `novsync`).
    ///
    /// # Errors
    /// Returns a human-readable error if `raw` is not one of the supported mode names.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("fifo") {
            Ok(Self::Fifo)
        } else if trimmed.eq_ignore_ascii_case("autovsync") {
            Ok(Self::AutoVsync)
        } else if trimmed.eq_ignore_ascii_case("novsync") {
            Ok(Self::NoVsync)
        } else {
            Err(format!("invalid present mode `{trimmed}`; expected `fifo`, `autovsync`, or `novsync`"))
        }
    }

    /// Canonical lowercase name of this present mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fifo => "fifo",
            Self::AutoVsync => "autovsync",
            Self::NoVsync => "novsync",
        }
    }

    /// Convert to the corresponding [`wgpu::PresentMode`].
    #[must_use]
    pub const fn to_wgpu(self) -> wgpu::PresentMode {
        match self {
            Self::Fifo => wgpu::PresentMode::Fifo,
            Self::AutoVsync => wgpu::PresentMode::AutoVsync,
            Self::NoVsync => wgpu::PresentMode::AutoNoVsync,
        }
    }
}

/// Resolved swap-chain presentation overrides and their provenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentationConfig {
    /// Optional swap-chain present mode override.
    pub mode: Option<PresentModeChoice>,
    /// Optional desired maximum frame latency override (`1..=3`).
    pub frame_latency: Option<u8>,
    /// Provenance tag (`"default"`, `"env"`, `"cli"`, or `"cli+env"`).
    pub source: &'static str,
}

impl Default for PresentationConfig {
    fn default() -> Self {
        Self { mode: None, frame_latency: None, source: "default" }
    }
}

impl PresentationConfig {
    /// Return `true` when either present mode or frame latency was explicitly overridden.
    #[must_use]
    pub const fn has_override(&self) -> bool {
        self.mode.is_some() || self.frame_latency.is_some()
    }
}

/// Parse and validate a frame-latency integer in `1..=3`.
///
/// # Errors
/// Returns a clear error string if `raw` is not an integer in `1..=3`.
pub fn parse_frame_latency(raw: &str) -> Result<u8, String> {
    let trimmed = raw.trim();
    let parsed = trimmed
        .parse::<u8>()
        .map_err(|_| format!("invalid frame latency `{trimmed}`; expected an integer in {MIN_FRAME_LATENCY}..={MAX_FRAME_LATENCY}"))?;
    if !(MIN_FRAME_LATENCY..=MAX_FRAME_LATENCY).contains(&parsed) {
        return Err(format!("invalid frame latency `{trimmed}`; expected an integer in {MIN_FRAME_LATENCY}..={MAX_FRAME_LATENCY}"));
    }
    Ok(parsed)
}

/// Resolve swap-chain presentation settings from CLI flags and environment variables.
///
/// CLI flags take precedence over `CURVEBOOK_PRESENT_MODE` and `CURVEBOOK_FRAME_LATENCY`.
/// Empty environment variables are treated as unset, while empty CLI flag values and any
/// unrecognized or out-of-range values return a clear error.
///
/// # Errors
/// Returns a descriptive error string when a CLI flag or non-empty environment variable is invalid.
pub fn resolve_presentation(
    cli_mode: Option<&str>,
    env_mode: Option<&str>,
    cli_latency: Option<&str>,
    env_latency: Option<&str>,
) -> Result<PresentationConfig, String> {
    let mut from_cli = false;
    let mut from_env = false;

    let mode = if let Some(raw) = cli_mode {
        from_cli = true;
        Some(PresentModeChoice::parse(raw).map_err(|err| format!("--present-mode: {err}"))?)
    } else if let Some(raw) = env_mode.map(str::trim).filter(|s| !s.is_empty()) {
        from_env = true;
        Some(PresentModeChoice::parse(raw).map_err(|err| format!("{ENV_PRESENT_MODE}: {err}"))?)
    } else {
        None
    };

    let frame_latency = if let Some(raw) = cli_latency {
        from_cli = true;
        Some(parse_frame_latency(raw).map_err(|err| format!("--frame-latency: {err}"))?)
    } else if let Some(raw) = env_latency.map(str::trim).filter(|s| !s.is_empty()) {
        from_env = true;
        Some(parse_frame_latency(raw).map_err(|err| format!("{ENV_FRAME_LATENCY}: {err}"))?)
    } else {
        None
    };

    let source = match (from_cli, from_env) {
        (true, true) => "cli+env",
        (true, false) => "cli",
        (false, true) => "env",
        (false, false) => "default",
    };

    Ok(PresentationConfig { mode, frame_latency, source })
}

/// Convert a [`PresentationConfig`] into an [`eframe::egui_wgpu::SurfaceConfig`], preserving
/// [`SurfaceConfig::LOW_LATENCY`] for any unset fields.
#[must_use]
pub fn to_surface_config(config: &PresentationConfig) -> SurfaceConfig {
    let mut surface = SurfaceConfig::LOW_LATENCY;
    if let Some(mode) = config.mode {
        surface.present_mode = mode.to_wgpu();
    }
    if let Some(latency) = config.frame_latency {
        surface.desired_maximum_frame_latency = Some(u32::from(latency));
    }
    surface
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_presentation_defaults_and_cli_over_env_precedence() -> Result<(), String> {
        let def = resolve_presentation(None, None, None, None)?;
        assert_eq!(def, PresentationConfig::default());
        assert!(!def.has_override());
        assert_eq!(to_surface_config(&def), SurfaceConfig::LOW_LATENCY);

        // Blank env values count as unset.
        let blank_env = resolve_presentation(None, Some("   "), None, Some(""))?;
        assert_eq!(blank_env, PresentationConfig::default());

        // Env-only overrides.
        let env_only = resolve_presentation(None, Some("FiFo"), None, Some("2"))?;
        assert_eq!(env_only, PresentationConfig { mode: Some(PresentModeChoice::Fifo), frame_latency: Some(2), source: "env" });
        assert!(env_only.has_override());

        // CLI overrides env even when env is invalid for the overridden field.
        let cli_over_env = resolve_presentation(Some("NoVsync"), Some("bogus"), Some("3"), Some("99"))?;
        assert_eq!(cli_over_env, PresentationConfig { mode: Some(PresentModeChoice::NoVsync), frame_latency: Some(3), source: "cli" });

        // Mixed CLI mode + env latency reports "cli+env".
        let mixed = resolve_presentation(Some("autovsync"), None, None, Some("1"))?;
        assert_eq!(mixed, PresentationConfig { mode: Some(PresentModeChoice::AutoVsync), frame_latency: Some(1), source: "cli+env" });

        Ok(())
    }

    #[test]
    fn resolve_presentation_rejects_invalid_modes_and_latencies() {
        for bad_mode in ["", "   ", "mailbox", "immediate", "vsync"] {
            let cli_err = resolve_presentation(Some(bad_mode), None, None, None);
            assert!(cli_err.is_err(), "expected error for CLI mode `{bad_mode}`");
        }
        assert!(resolve_presentation(None, Some("mailbox"), None, None).is_err());

        for bad_latency in ["", "0", "4", "-1", "two", "256"] {
            let cli_err = resolve_presentation(None, None, Some(bad_latency), None);
            assert!(cli_err.is_err(), "expected error for CLI latency `{bad_latency}`");
        }
        assert!(resolve_presentation(None, None, None, Some("0")).is_err());
        assert!(resolve_presentation(None, None, None, Some("4")).is_err());
    }

    #[test]
    fn to_surface_config_maps_all_present_modes_and_frame_latencies() {
        let fifo = to_surface_config(&PresentationConfig { mode: Some(PresentModeChoice::Fifo), frame_latency: Some(2), source: "cli" });
        assert_eq!(fifo.present_mode, wgpu::PresentMode::Fifo);
        assert_eq!(fifo.desired_maximum_frame_latency, Some(2));

        let auto_vsync = to_surface_config(&PresentationConfig { mode: Some(PresentModeChoice::AutoVsync), frame_latency: Some(1), source: "cli" });
        assert_eq!(auto_vsync.present_mode, wgpu::PresentMode::AutoVsync);
        assert_eq!(auto_vsync.desired_maximum_frame_latency, Some(1));

        let no_vsync = to_surface_config(&PresentationConfig { mode: Some(PresentModeChoice::NoVsync), frame_latency: Some(3), source: "cli" });
        assert_eq!(no_vsync.present_mode, wgpu::PresentMode::AutoNoVsync);
        assert_eq!(no_vsync.desired_maximum_frame_latency, Some(3));
    }
}
