#![forbid(unsafe_code)]

//! Zero-`unsafe` physical monitor PPI discovery and calibration override for "Actual Print Size"
//! (100% physical zoom) on Layout and Graph Sheets.
//!
//! Resolution precedence:
//! 1. Explicit user calibration override (`display_ppi_override: Option<f64>`) from preferences.
//! 2. Background OS display probe where available (bounded, clean-environment `xrandr --query` on
//!    Linux/X11) validated against a square-pixel sanity check (`axes_agree <= 0.10`).
//! 3. Safe logical default (`96.0` PPI) when physical monitor dimensions are unavailable or
//!    anomalous.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::time::Duration;

use curvebook_platform::sync::Mutex;

/// Standard logical display density fallback when physical monitor size is unavailable.
pub const DEFAULT_SCREEN_PPI: f64 = 96.0;
/// Lower sanity bound for physical monitor PPI (points per physical inch).
pub const MIN_SCREEN_PPI: f64 = 48.0;
/// Upper sanity bound for physical monitor PPI (points per physical inch).
pub const MAX_SCREEN_PPI: f64 = 600.0;
/// Maximum allowed relative asymmetry between horizontal and vertical physical PPI (`10%`).
pub const MAX_AXIS_ASYMMETRY: f64 = 0.10;
const MM_PER_INCH: f64 = 25.4;

/// Compute logical points-per-physical-inch from logical pixel dimensions and physical screen
/// dimensions in millimeters.
///
/// Returns `None` if any dimension is non-finite/non-positive, if the resulting density lies
/// outside `[MIN_SCREEN_PPI, MAX_SCREEN_PPI]`, or if horizontal and vertical densities disagree
/// by more than [`MAX_AXIS_ASYMMETRY`] (square-pixel sanity check).
#[must_use]
pub fn compute_physical_ppi(logical_w: f64, logical_h: f64, physical_mm_w: f64, physical_mm_h: f64) -> Option<f64> {
    if !logical_w.is_finite()
        || !logical_h.is_finite()
        || !physical_mm_w.is_finite()
        || !physical_mm_h.is_finite()
        || logical_w <= 0.0
        || logical_h <= 0.0
        || physical_mm_w <= 0.0
        || physical_mm_h <= 0.0
    {
        return None;
    }
    let inches_w = physical_mm_w / MM_PER_INCH;
    let inches_h = physical_mm_h / MM_PER_INCH;
    if !inches_w.is_normal() || !inches_h.is_normal() {
        return None;
    }
    let ppi_x = logical_w / inches_w;
    let ppi_y = logical_h / inches_h;
    if !ppi_x.is_finite() || !ppi_y.is_finite() {
        return None;
    }
    if !(MIN_SCREEN_PPI..=MAX_SCREEN_PPI).contains(&ppi_x) || !(MIN_SCREEN_PPI..=MAX_SCREEN_PPI).contains(&ppi_y) {
        return None;
    }
    let max_axis = ppi_x.max(ppi_y);
    if !max_axis.is_normal() || (ppi_x - ppi_y).abs() / max_axis > MAX_AXIS_ASYMMETRY {
        return None;
    }
    Some(0.5 * (ppi_x + ppi_y))
}

/// Resolve the active screen PPI from an optional OS-detected value and an optional user
/// calibration override, falling back to [`DEFAULT_SCREEN_PPI`].
#[must_use]
pub fn resolve_effective_ppi(detected_ppi: Option<f64>, display_ppi_override: Option<f64>) -> f64 {
    if let Some(ov) = display_ppi_override
        && ov.is_finite()
        && (MIN_SCREEN_PPI..=MAX_SCREEN_PPI).contains(&ov)
    {
        return ov;
    }
    if let Some(det) = detected_ppi
        && det.is_finite()
        && (MIN_SCREEN_PPI..=MAX_SCREEN_PPI).contains(&det)
    {
        return det;
    }
    DEFAULT_SCREEN_PPI
}

/// Resolve the active screen PPI (in egui logical points per physical inch) from an optional
/// OS-detected 100%-UI-scale value, an optional user calibration override, and the active CurveBook
/// `ui_scale` zoom factor (`CB-1570`).
#[must_use]
pub fn resolve_effective_ppi_for_ui_scale(detected_ppi: Option<f64>, display_ppi_override: Option<f64>, ui_scale: f64) -> f64 {
    let base_ppi = resolve_effective_ppi(detected_ppi, display_ppi_override);
    let scale = if ui_scale.is_finite() && (0.25..=8.0).contains(&ui_scale) { ui_scale } else { 1.0 };
    base_ppi / scale
}

/// Parse `xrandr --query` stdout and compute the primary (or first connected) display's logical
/// PPI given the current `scale_factor`.
#[must_use]
pub fn parse_xrandr_primary_ppi(stdout: &str, scale_factor: f64) -> Option<f64> {
    if !scale_factor.is_normal() || scale_factor <= 0.0 {
        return None;
    }
    let mut first_connected: Option<f64> = None;
    for line in stdout.lines() {
        if !line.contains(" connected ") {
            continue;
        }
        let is_primary = line.contains(" primary ");
        if let Some(ppi) = parse_xrandr_output_line(line, scale_factor) {
            if is_primary {
                return Some(ppi);
            }
            if first_connected.is_none() {
                first_connected = Some(ppi);
            }
        }
    }
    first_connected
}

fn parse_xrandr_output_line(line: &str, scale_factor: f64) -> Option<f64> {
    let mut tokens = line.split_whitespace();
    let mut geom: Option<(f64, f64)> = None;
    for token in tokens.by_ref() {
        if let Some(dims) = parse_xrandr_geometry_token(token) {
            geom = Some(dims);
            break;
        }
    }
    let (phys_w, phys_h) = geom?;
    // In `xrandr --query`, pixel geometry reflects the active rotation while physical `Wmm x Hmm`
    // stays in the panel's native orientation. Any active rotation token (`left`/`right`/`inverted`)
    // appears between the geometry token and the parenthesized list of supported rotations (`CB-1988`).
    let mut quarter_turn_rotated = false;
    for token in tokens {
        if token.starts_with('(') || token.ends_with("mm") {
            break;
        }
        if matches!(token, "left" | "right") {
            quarter_turn_rotated = true;
            break;
        }
    }
    let (raw_mm_w, raw_mm_h) = parse_xrandr_mm_pair(line)?;
    let (mm_w, mm_h) = if quarter_turn_rotated { (raw_mm_h, raw_mm_w) } else { (raw_mm_w, raw_mm_h) };
    compute_physical_ppi(phys_w / scale_factor, phys_h / scale_factor, mm_w, mm_h)
}

fn parse_xrandr_geometry_token(token: &str) -> Option<(f64, f64)> {
    let mode = token.split('+').next()?;
    let (w_str, h_str) = mode.split_once('x')?;
    let w: u32 = w_str.parse().ok()?;
    let h: u32 = h_str.parse().ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    Some((f64::from(w), f64::from(h)))
}

fn parse_xrandr_mm_pair(line: &str) -> Option<(f64, f64)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    for window in tokens.windows(3) {
        let [w_tok, sep, h_tok] = *window else {
            continue;
        };
        if sep != "x" {
            continue;
        }
        if let (Some(w_raw), Some(h_raw)) = (w_tok.strip_suffix("mm"), h_tok.strip_suffix("mm"))
            && let (Ok(w), Ok(h)) = (w_raw.parse::<u32>(), h_raw.parse::<u32>())
            && w > 0
            && h > 0
        {
            return Some((f64::from(w), f64::from(h)));
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn probe_os_physical_ppi(scale_factor: f64) -> Option<f64> {
    let display = std::env::var("DISPLAY").ok().filter(|v| !v.is_empty())?;
    let mut cmd = curvebook_platform::process::ProcessCommand::new("xrandr")
        .arg("--query")
        .env("DISPLAY", display)
        .wall_timeout(Duration::from_secs(2))
        .idle_timeout(Duration::from_secs(2))
        .max_output_bytes(64 * 1024);
    if let Some(xauth) = std::env::var("XAUTHORITY").ok().filter(|v| !v.is_empty()) {
        cmd = cmd.env("XAUTHORITY", xauth);
    }
    let out = cmd.run().ok()?;
    if !out.success {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_xrandr_primary_ppi(&text, scale_factor)
}

#[cfg(not(target_os = "linux"))]
fn probe_os_physical_ppi(_scale_factor: f64) -> Option<f64> {
    None
}

/// Non-blocking per-host tracker that caches background OS physical PPI probes and user
/// calibration overrides for the desktop UI thread.
pub struct ScreenDensityTracker {
    detected_ppi: Arc<Mutex<Option<f64>>>,
    probe_in_flight: Arc<AtomicBool>,
    last_probed_scale_bits: Option<u32>,
    display_ppi_override: Option<f64>,
    ui_scale: f64,
}

impl Default for ScreenDensityTracker {
    fn default() -> Self {
        Self {
            detected_ppi: Arc::new(Mutex::named("screen_density_ppi", None)),
            probe_in_flight: Arc::new(AtomicBool::new(false)),
            last_probed_scale_bits: None,
            display_ppi_override: None,
            ui_scale: 1.0,
        }
    }
}

impl ScreenDensityTracker {
    /// Update the cached user calibration override and trigger a bounded background OS probe when
    /// `native_scale_factor` changes (or on first observation). Never blocks the UI thread.
    pub fn maybe_refresh(&mut self, scale_factor: f32, display_ppi_override: Option<f64>) {
        self.maybe_refresh_for_ui_scale(scale_factor, 1.0, display_ppi_override);
    }

    /// Update the cached user calibration override, CurveBook UI scale factor, and trigger a
    /// bounded background OS probe using the monitor's `native_scale_factor` (`CB-1570`).
    pub fn maybe_refresh_for_ui_scale(&mut self, native_scale_factor: f32, ui_scale: f32, display_ppi_override: Option<f64>) {
        self.display_ppi_override = display_ppi_override;
        let ui_scale_f64 = f64::from(ui_scale);
        self.ui_scale = if ui_scale_f64.is_finite() && (0.25..=8.0).contains(&ui_scale_f64) { ui_scale_f64 } else { 1.0 };
        if display_ppi_override.is_some() {
            return;
        }
        let scale = if native_scale_factor.is_finite() && native_scale_factor > 0.0 { native_scale_factor } else { 1.0 };
        let bits = scale.to_bits();
        if self.last_probed_scale_bits == Some(bits) {
            return;
        }
        if self.probe_in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        self.last_probed_scale_bits = Some(bits);
        let slot = Arc::clone(&self.detected_ppi);
        let in_flight = Arc::clone(&self.probe_in_flight);
        let spawned = std::thread::Builder::new().name(String::from("cb-screen-density")).spawn(move || {
            let detected = probe_os_physical_ppi(f64::from(scale));
            if let Ok(mut guard) = slot.lock() {
                *guard = detected;
            }
            in_flight.store(false, Ordering::Release);
        });
        if spawned.is_err() {
            self.probe_in_flight.store(false, Ordering::Release);
        }
    }

    /// Return the current effective screen PPI (egui points per physical inch) without blocking.
    #[must_use]
    pub fn effective_ppi(&self) -> f32 {
        let detected = self.detected_ppi.try_lock().ok().and_then(|g| *g);
        #[allow(clippy::cast_possible_truncation)]
        {
            resolve_effective_ppi_for_ui_scale(detected, self.display_ppi_override, self.ui_scale) as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_SCREEN_PPI, ScreenDensityTracker, compute_physical_ppi, parse_xrandr_primary_ppi, resolve_effective_ppi,
        resolve_effective_ppi_for_ui_scale,
    };

    #[test]
    fn compute_physical_ppi_computes_accurate_density_and_rejects_non_square_pixels() {
        // 27" 2560x1440 monitor at 1.0x scale: 597mm x 336mm -> ~108.9 PPI.
        let ppi = compute_physical_ppi(2560.0, 1440.0, 597.0, 336.0).expect("valid 27-inch QHD monitor");
        assert!((ppi - 108.9).abs() < 0.5, "unexpected PPI: {ppi}");

        // Retina 2x logical 1440x900 on 304mm x 190mm -> ~120.3 PPI.
        let retina = compute_physical_ppi(1440.0, 900.0, 304.0, 190.0).expect("valid HiDPI logical PPI");
        assert!((retina - 120.3).abs() < 0.5, "unexpected Retina logical PPI: {retina}");

        // Reject wildly non-square aspect ratios (>10% axis asymmetry).
        assert!(compute_physical_ppi(2560.0, 1440.0, 597.0, 597.0).is_none());
        // Reject zero/negative/NaN/out-of-range dimensions.
        assert!(compute_physical_ppi(0.0, 1440.0, 597.0, 336.0).is_none());
        assert!(compute_physical_ppi(2560.0, 1440.0, 0.0, 336.0).is_none());
        assert!(compute_physical_ppi(f64::NAN, 1440.0, 597.0, 336.0).is_none());
        assert!(compute_physical_ppi(100.0, 100.0, 500.0, 500.0).is_none()); // ~5 PPI < MIN
    }

    #[test]
    fn resolve_effective_ppi_honors_user_override_then_detected_then_default() {
        assert!((resolve_effective_ppi(Some(110.0), Some(144.0)) - 144.0).abs() < 1e-6);
        assert!((resolve_effective_ppi(Some(110.0), None) - 110.0).abs() < 1e-6);
        assert!((resolve_effective_ppi(None, None) - DEFAULT_SCREEN_PPI).abs() < 1e-6);
        // Invalid overrides fall back cleanly.
        assert!((resolve_effective_ppi(Some(110.0), Some(f64::NAN)) - 110.0).abs() < 1e-6);
        assert!((resolve_effective_ppi(Some(110.0), Some(10.0)) - 110.0).abs() < 1e-6);
    }

    #[test]
    fn parse_xrandr_primary_ppi_prefers_primary_and_applies_scale_factor() {
        let sample = "\
Screen 0: minimum 320 x 200, current 4480 x 1440, maximum 16384 x 16384
HDMI-1 connected 1920x1080+2560+0 (normal left inverted right x axis y axis) 527mm x 296mm
DP-1 connected primary 2560x1440+0+0 (normal left inverted right x axis y axis) 597mm x 336mm
   2560x1440     59.95*+
";
        let ppi_1x = parse_xrandr_primary_ppi(sample, 1.0).expect("parse primary xrandr output");
        assert!((ppi_1x - 108.9).abs() < 0.5, "got {ppi_1x}");
        let ppi_2x = parse_xrandr_primary_ppi(sample, 2.0).expect("parse 2x scaled xrandr output");
        assert!((ppi_2x - 54.45).abs() < 0.5, "got {ppi_2x}");
        assert!(parse_xrandr_primary_ppi(sample, 0.0).is_none());
    }

    #[test]
    fn screen_density_tracker_respects_override_without_blocking() {
        let mut tracker = ScreenDensityTracker::default();
        assert!((f64::from(tracker.effective_ppi()) - DEFAULT_SCREEN_PPI).abs() < 1e-3);
        tracker.maybe_refresh(1.0, Some(128.0));
        assert!((tracker.effective_ppi() - 128.0).abs() < 1e-3);
    }

    #[test]
    fn cb_1570_effective_ppi_scales_inversely_with_ui_scale() {
        // Default 96 PPI at 100%, 150%, 200%, 300% UI scale.
        assert!((resolve_effective_ppi_for_ui_scale(None, None, 1.0) - 96.0).abs() < 1e-6);
        assert!((resolve_effective_ppi_for_ui_scale(None, None, 1.5) - 64.0).abs() < 1e-6);
        assert!((resolve_effective_ppi_for_ui_scale(None, None, 2.0) - 48.0).abs() < 1e-6);
        assert!((resolve_effective_ppi_for_ui_scale(None, None, 3.0) - 32.0).abs() < 1e-6);

        // User calibration override also divides by UI scale so physical print size stays constant.
        let mut tracker = ScreenDensityTracker::default();
        tracker.maybe_refresh_for_ui_scale(1.0, 1.5, Some(120.0));
        assert!((tracker.effective_ppi() - 80.0).abs() < 1e-3);
    }

    #[test]
    fn parse_xrandr_primary_ppi_swaps_physical_mm_for_left_and_right_rotations() {
        // 27" 2560x1440 panel (597mm x 336mm -> ~108.9 PPI) rotated 90° left or right (`CB-1988`).
        let rotated_left = "\
Screen 0: minimum 320 x 200, current 1440 x 2560, maximum 16384 x 16384
DP-1 connected primary 1440x2560+0+0 left (normal left inverted right x axis y axis) 597mm x 336mm
";
        let ppi_left = parse_xrandr_primary_ppi(rotated_left, 1.0).expect("parse left-rotated xrandr output");
        assert!((ppi_left - 108.9).abs() < 0.5, "left-rotated PPI mismatch: {ppi_left}");

        let rotated_right_reflected = "\
Screen 0: minimum 320 x 200, current 1440 x 2560, maximum 16384 x 16384
DP-1 connected primary 1440x2560+0+0 right X axis (normal left inverted right x axis y axis) 597mm x 336mm
";
        let ppi_right = parse_xrandr_primary_ppi(rotated_right_reflected, 1.0).expect("parse right-rotated xrandr output");
        assert!((ppi_right - 108.9).abs() < 0.5, "right-rotated PPI mismatch: {ppi_right}");

        // 180° inverted keeps landscape pixel dimensions paired with landscape mm dimensions.
        let inverted = "\
Screen 0: minimum 320 x 200, current 2560 x 1440, maximum 16384 x 16384
DP-1 connected primary 2560x1440+0+0 inverted (normal left inverted right x axis y axis) 597mm x 336mm
";
        let ppi_inv = parse_xrandr_primary_ppi(inverted, 1.0).expect("parse inverted xrandr output");
        assert!((ppi_inv - 108.9).abs() < 0.5, "inverted PPI mismatch: {ppi_inv}");
    }
}
