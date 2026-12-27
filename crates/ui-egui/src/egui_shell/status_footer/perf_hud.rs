//! Opt-in compact performance telemetry readout (`CURVEBOOK_PERF_HUD=1`).

use std::sync::OnceLock;
use std::time::Instant;

/// Maximum inter-frame gap (ms) considered part of an active repaint burst.
pub const ACTIVE_REPAINT_MAX_GAP_MS: f64 = 250.0;

/// Minimum consecutive active repaints within `ACTIVE_REPAINT_MAX_GAP_MS` before reporting FPS.
pub const MIN_CONSECUTIVE_ACTIVE_FRAMES: u32 = 3;

/// Exponential smoothing factor for frame duration and FPS.
const EMA_ALPHA: f64 = 0.2;

/// Cached check for the opt-in `CURVEBOOK_PERF_HUD=1` environment variable.
#[must_use]
pub fn perf_hud_env_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("CURVEBOOK_PERF_HUD").ok().is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes" | "YES")))
}

/// Rolling frame-duration and FPS tracker for the opt-in footer telemetry chip.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PerfTelemetryState {
    last_frame_instant: Option<Instant>,
    smoothed_ui_ms: f64,
    smoothed_fps: f64,
    consecutive_active_frames: u32,
    has_ui_sample: bool,
}

impl PerfTelemetryState {
    /// Record a new frame at `now`, updating exponentially smoothed `ui_ms` and `fps` when
    /// consecutive repaints occur within `ACTIVE_REPAINT_MAX_GAP_MS`.
    pub fn record_frame(&mut self, now: Instant) {
        if let Some(prev) = self.last_frame_instant {
            let dt_ms = now.saturating_duration_since(prev).as_secs_f64() * 1_000.0;
            if dt_ms.is_finite() && dt_ms > 0.0 && dt_ms <= ACTIVE_REPAINT_MAX_GAP_MS {
                self.consecutive_active_frames = self.consecutive_active_frames.saturating_add(1);
                self.smoothed_ui_ms = if self.has_ui_sample { self.smoothed_ui_ms * (1.0 - EMA_ALPHA) + dt_ms * EMA_ALPHA } else { dt_ms };
                let inst_fps = 1_000.0 / dt_ms;
                self.smoothed_fps =
                    if self.consecutive_active_frames <= 1 { inst_fps } else { self.smoothed_fps * (1.0 - EMA_ALPHA) + inst_fps * EMA_ALPHA };
                self.has_ui_sample = true;
            } else {
                self.consecutive_active_frames = 0;
            }
        }
        self.last_frame_instant = Some(now);
    }

    /// Format the compact monospace readout (`render 4.2 ms · ui 1.1 ms · 60 fps`).
    #[must_use]
    pub fn format_readout(&self, last_render_ms: Option<f64>) -> String {
        let render_str = match last_render_ms {
            Some(ms) if ms.is_finite() && ms > 0.0 => format!("render {ms:.1} ms"),
            _ => String::from("render – ms"),
        };
        let ui_str = if self.has_ui_sample && self.smoothed_ui_ms.is_finite() {
            format!("ui {:.1} ms", self.smoothed_ui_ms)
        } else {
            String::from("ui – ms")
        };
        let fps_str = if self.consecutive_active_frames >= MIN_CONSECUTIVE_ACTIVE_FRAMES && self.smoothed_fps.is_finite() && self.smoothed_fps > 0.0 {
            format!("{:.0} fps", self.smoothed_fps.round())
        } else {
            String::from("– fps")
        };
        format!("{render_str} · {ui_str} · {fps_str}")
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::PerfTelemetryState;
    use crate::egui_shell::status_footer::StatusFooterEguiState;
    use crate::egui_shell::status_footer::layout_fit::{
        FooterCollapseInputs, PreviewFilterCollapse, QuickStatsVerbosity, required_footer_eff_w, solve_footer_collapse_state,
    };

    #[test]
    fn perf_telemetry_suppresses_fps_on_idle_frames_and_reports_after_three_active_repaints() {
        let mut hud = PerfTelemetryState::default();
        let t0 = Instant::now();
        hud.record_frame(t0);
        assert_eq!(hud.format_readout(Some(4.2)), "render 4.2 ms · ui – ms · – fps");

        // 1st active frame (16 ms) -> still under 3 consecutive repaints
        hud.record_frame(t0 + Duration::from_millis(16));
        assert!(hud.format_readout(Some(4.2)).ends_with("· – fps"));

        // 2nd active frame -> still under 3
        hud.record_frame(t0 + Duration::from_millis(32));
        assert!(hud.format_readout(Some(4.2)).ends_with("· – fps"));

        // 3rd active frame -> FPS now reported (~63 fps for 16 ms frames)
        hud.record_frame(t0 + Duration::from_millis(48));
        let readout = hud.format_readout(Some(4.2));
        assert!(readout.starts_with("render 4.2 ms · ui 16.0 ms · "), "unexpected readout: {readout}");
        assert!(!readout.ends_with("· – fps"), "expected numeric fps after 3 active frames: {readout}");

        // Idle gap (> 250 ms) resets FPS back to `– fps` so idle frames never show bogus `1 fps`
        hud.record_frame(t0 + Duration::from_millis(900));
        assert!(hud.format_readout(Some(4.2)).ends_with("· – fps"));
    }

    #[test]
    fn footer_collapse_drops_perf_telemetry_first_and_default_is_disabled() {
        assert!(!StatusFooterEguiState::default().show_perf_telemetry);

        let base_inputs = FooterCollapseInputs {
            eff_w: 1400.0,
            show_rulers: true,
            show_zoom: true,
            show_preview_filter: true,
            show_perf_telemetry: false,
            has_quick_stats: true,
            has_link: false,
            is_graph_or_layout: false,
            preview_label_eff_w: 84.0,
        };
        let default_collapse = solve_footer_collapse_state(&base_inputs);
        assert!(!default_collapse.hide_perf_telemetry);
        assert!(!default_collapse.hide_rulers);
        assert_eq!(default_collapse.preview_filter, PreviewFilterCollapse::IconAndLabel);
        assert_eq!(default_collapse.quick_stats, QuickStatsVerbosity::Full);

        // Compute the exact width needed without perf telemetry; enabling perf telemetry at that
        // width must collapse ONLY `hide_perf_telemetry` while keeping rulers, preview, and stats.
        let exact_without_perf = required_footer_eff_w(default_collapse, &base_inputs);
        let with_perf = FooterCollapseInputs { eff_w: exact_without_perf, show_perf_telemetry: true, ..base_inputs };
        let collapsed = solve_footer_collapse_state(&with_perf);
        assert!(collapsed.hide_perf_telemetry, "perf telemetry must collapse first");
        assert!(!collapsed.hide_rulers, "rulers must stay visible when dropping perf telemetry frees enough width");
        assert_eq!(collapsed.preview_filter, PreviewFilterCollapse::IconAndLabel);
        assert_eq!(collapsed.quick_stats, QuickStatsVerbosity::Full);

        // With plenty of room, perf telemetry stays visible.
        let wide_with_perf = FooterCollapseInputs { eff_w: exact_without_perf + 300.0, show_perf_telemetry: true, ..base_inputs };
        let wide = solve_footer_collapse_state(&wide_with_perf);
        assert!(!wide.hide_perf_telemetry);
    }
}
