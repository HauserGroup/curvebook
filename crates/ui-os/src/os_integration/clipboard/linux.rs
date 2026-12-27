//! Linux Wayland (`wl-copy`) and X11 (`xclip`) clipboard bundle adapter (`R34.11`).
//!
//! ## Platform multi-flavor constraint (Wayland & X11)
//! Unlike macOS (`NSPasteboard`) and Windows (`SetClipboardData`), neither `wl-copy` nor `xclip`
//! can advertise multiple distinct MIME types (`image/png`, `application/pdf`, `image/svg+xml`)
//! simultaneously in a single invocation: each invocation takes ownership of the selection and
//! replaces any previously offered MIME types. Serving simultaneous multi-flavor vector + raster
//! offers on Linux requires running a persistent clipboard-owner event loop (`wl_data_device` /
//! `zwlr_data_control` on Wayland or an X11 `SelectionRequest` owner window) that stays resident
//! to answer target-negotiation requests from paste clients.
//!
//! To keep CurveBook's OS adapters bounded, subprocess-isolated, and free of background display
//! server daemons, Linux submits the highest-compatibility non-empty payload in priority order
//! (`image/png` -> `application/pdf` -> `image/svg+xml`) via `wl-copy` (when `WAYLAND_DISPLAY` is
//! set) or `xclip` (when `DISPLAY` is set).

use super::super::{OsAdapterStatus, OsCommandCandidate, has_nonempty_env, spawn_candidate_discard_output};
use super::worker::{BINARY_OP_TIMEOUT, run_on_clipboard_worker};
use super::{ClipboardBundle, os_pasteboard_write_candidates};

pub(super) fn write_os_clipboard_bundle_platform(bundle: &ClipboardBundle, _flavors: &[&str]) -> Result<OsAdapterStatus, String> {
    if os_pasteboard_write_candidates().is_empty() {
        return Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"));
    }

    let use_wayland = has_nonempty_env("WAYLAND_DISPLAY");
    let use_x11 = has_nonempty_env("DISPLAY");
    let payloads: Vec<(&'static str, &'static str, Vec<u8>)> = [
        ("image/png", "png", bundle.png_bytes.as_slice()),
        ("application/pdf", "pdf", bundle.pdf_bytes.as_slice()),
        ("image/svg+xml", "svg", bundle.svg.as_bytes()),
    ]
    .into_iter()
    .filter(|(_, _, bytes)| !bytes.is_empty())
    .map(|(mime, flavor, bytes)| (mime, flavor, bytes.to_vec()))
    .collect();

    match run_on_clipboard_worker(BINARY_OP_TIMEOUT, "write_bundle", move || {
        for (mime, flavor, bytes) in payloads {
            let mut candidates = Vec::new();
            if use_wayland {
                candidates.push(OsCommandCandidate::new("wl-copy", &["--type", mime]));
            }
            if use_x11 {
                candidates.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-t", mime]));
            }
            for candidate in &candidates {
                if let Ok(Some(_output)) = spawn_candidate_discard_output(candidate, Some(&bytes)) {
                    return OsAdapterStatus::submitted(
                        candidate.program.clone(),
                        format!("wrote {} bytes as {mime} (flavor: {flavor})", bytes.len()),
                    );
                }
            }
        }
        OsAdapterStatus::unavailable(
            "os-pasteboard",
            "binary figure clipboard backend unavailable; refusing to overwrite clipboard with placeholder text",
        )
    }) {
        Ok(status) => Ok(status),
        Err(err) => Ok(OsAdapterStatus::unavailable("os-pasteboard", err.to_string())),
    }
}
