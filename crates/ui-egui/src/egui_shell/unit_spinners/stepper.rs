//! Preset-stop stepping and relative-percentage draft parsing for scrubbable unit spinners.

use curvebook_math::SafeClamp;

use crate::grid_view::parse_localized_number_input;
use crate::i18n::LocalePreset;

/// Upper bound on discrete step iterations in [`step_through_stops`] to keep UI stepping O(1).
pub const MAX_STEP_COUNT: i32 = 1_000;

/// Canonical typographic stroke-width stops in points (`pt`).
pub const STROKE_WIDTH_STOPS: &[f64] = &[0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];

/// Canonical data-marker size stops in points (`pt`).
pub const MARKER_SIZE_STOPS: &[f64] = &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 24.0];

/// Canonical typographic font-size stops in points (`pt`).
pub const FONT_SIZE_STOPS: &[f64] = &[6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 48.0, 72.0];

/// Snap `value` to the next clean multiple of `step` in direction `dir` (`> 0` up, `< 0` down).
///
/// Guards non-finite inputs and subnormal/non-positive `step` values (dividing directly by `step`
/// rather than multiplying by `1.0 / step`), returning `value` unchanged on degenerate inputs.
#[must_use]
pub fn step_to_multiple(value: f64, step: f64, dir: f64) -> f64 {
    if !value.is_finite() || !step.is_normal() || step <= 0.0 || !dir.is_finite() || dir == 0.0 {
        return value;
    }
    let q = value / step;
    if !q.is_finite() {
        return value;
    }
    let tol = 1e-9 * q.abs().max(1.0);
    let target_q = if dir > 0.0 {
        let floored = q.floor();
        if (q - (floored + 1.0)).abs() <= tol { floored + 2.0 } else { floored + 1.0 }
    } else {
        let ceiled = q.ceil();
        if (q - (ceiled - 1.0)).abs() <= tol { ceiled - 2.0 } else { ceiled - 1.0 }
    };
    let next = target_q * step;
    if !next.is_finite() {
        return value;
    }
    if next == 0.0 { 0.0 } else { next }
}

/// Advance `value` by `steps` discrete ticks (bounded to `<= MAX_STEP_COUNT`), snapping to the
/// nearest preset value in `stops` or clean multiple of `step`, and skipping candidates that format
/// identically to the current value according to `same_display`.
#[must_use]
pub fn step_through_stops(value: f64, step: f64, steps: i32, stops: &[f64], same_display: impl Fn(f64, f64) -> bool) -> f64 {
    if !value.is_finite() || !step.is_normal() || step <= 0.0 || steps == 0 {
        return value;
    }
    let dir = if steps > 0 { 1.0 } else { -1.0 };
    let count = steps.unsigned_abs().min(MAX_STEP_COUNT.unsigned_abs());
    let mut cur = value;

    for _ in 0..count {
        let next_stop = nearest_distinct_stop(cur, dir, stops, &same_display);
        let next_mult = next_distinct_multiple(cur, step, dir, &same_display);
        let chosen = match (next_stop, next_mult) {
            (Some(s), Some(m)) => {
                if dir > 0.0 {
                    s.min(m)
                } else {
                    s.max(m)
                }
            }
            (Some(s), None) => s,
            (None, Some(m)) => m,
            (None, None) => break,
        };
        if !chosen.is_finite() {
            break;
        }
        cur = if chosen == 0.0 { 0.0 } else { chosen };
    }
    cur
}

fn nearest_distinct_stop(cur: f64, dir: f64, stops: &[f64], same_display: &impl Fn(f64, f64) -> bool) -> Option<f64> {
    let mut best: Option<f64> = None;
    for &stop in stops {
        if !stop.is_finite() {
            continue;
        }
        let in_dir = if dir > 0.0 { stop > cur } else { stop < cur };
        if !in_dir || same_display(cur, stop) {
            continue;
        }
        best = match best {
            Some(prev) => Some(if dir > 0.0 { prev.min(stop) } else { prev.max(stop) }),
            None => Some(stop),
        };
    }
    best
}

fn next_distinct_multiple(cur: f64, step: f64, dir: f64, same_display: &impl Fn(f64, f64) -> bool) -> Option<f64> {
    const MAX_DISPLAY_SKIP: usize = 16;
    let mut cand = cur;
    for _ in 0..MAX_DISPLAY_SKIP {
        let next = step_to_multiple(cand, step, dir);
        if !next.is_finite() || (next - cand).abs() == 0.0 {
            return None;
        }
        if !same_display(cur, next) {
            return Some(next);
        }
        cand = next;
    }
    Some(cand)
}

/// Parse a relative-percentage draft such as `"50%"` or `"125,5%"` against `start_value` using
/// `parse_localized_number_input` under the active [`LocalePreset`], clamping the scaled result to
/// `[min, max]` via [`SafeClamp::clamp_or_lo`].
///
/// Returns `None` when `raw` does not end with `'%'`, cannot be parsed as a finite localized number,
/// or `start_value` is non-finite.
#[must_use]
pub fn parse_relative_percent_draft(raw: &str, start_value: f64, locale: &LocalePreset, min: f64, max: f64) -> Option<f64> {
    if !start_value.is_finite() {
        return None;
    }
    let num_part = raw.trim().strip_suffix('%')?.trim();
    if num_part.is_empty() {
        return None;
    }
    let pct = parse_localized_number_input(num_part, locale).filter(|v| v.is_finite())?;
    let scaled = start_value * (pct / 100.0);
    if !scaled.is_finite() {
        return None;
    }
    let lo = min.min(max);
    let hi = min.max(max);
    let clamped = scaled.clamp_or_lo(lo, hi);
    Some(if clamped == 0.0 { 0.0 } else { clamped })
}
