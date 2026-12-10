use super::super::{OsAdapterStatus, OsCommandCandidate, has_nonempty_env, spawn_candidate_discard_output};
use super::{ClipboardBundle, os_pasteboard_write_candidates};

pub(super) fn write_os_clipboard_bundle_platform(bundle: &ClipboardBundle, _flavors: &[&str]) -> Result<OsAdapterStatus, String> {
    if os_pasteboard_write_candidates().is_empty() {
        return Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"));
    }

    let mime_payloads: [(&str, &str, &[u8]); 3] =
        [("image/png", "png", &bundle.png_bytes), ("application/pdf", "pdf", &bundle.pdf_bytes), ("image/svg+xml", "svg", bundle.svg.as_bytes())];
    for (mime, flavor, bytes) in mime_payloads {
        if bytes.is_empty() {
            continue;
        }
        let mut candidates = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            candidates.push(OsCommandCandidate::new("wl-copy", &["--type", mime]));
        }
        if has_nonempty_env("DISPLAY") {
            candidates.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-t", mime]));
        }
        for candidate in &candidates {
            if let Ok(Some(_output)) = spawn_candidate_discard_output(candidate, Some(bytes)) {
                return Ok(OsAdapterStatus::submitted(
                    candidate.program.clone(),
                    format!("wrote {} bytes as {mime} (flavor: {flavor})", bytes.len()),
                ));
            }
        }
    }

    Ok(OsAdapterStatus::unavailable(
        "os-pasteboard",
        "binary figure clipboard backend unavailable; refusing to overwrite clipboard with placeholder text",
    ))
}
