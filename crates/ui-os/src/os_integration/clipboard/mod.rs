mod bundle;
#[cfg(all(unix, not(target_os = "macos")))]
pub(super) mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
pub(super) mod windows;
mod worker;

pub use self::bundle::{ClipboardBundle, ClipboardFlavors, FIGURE_CLIPBOARD_DPI, build_cf_html_payload};

#[cfg(all(unix, not(target_os = "macos")))]
use self::linux::write_os_clipboard_bundle_platform;
#[cfg(target_os = "macos")]
use self::macos::write_os_clipboard_bundle_platform;
#[cfg(target_os = "windows")]
use self::windows::write_os_clipboard_bundle_platform;

pub(super) use self::worker::shutdown_clipboard_worker;

use curvebook_doc::MAX_IMAGE_ASSET_BYTES;
use curvebook_platform::process::DEFAULT_MAX_OUTPUT_BYTES;

use crate::error::UiOsError;

#[cfg(any(target_os = "macos", target_os = "windows"))]
use super::StageDirGuard;
#[cfg(all(unix, not(target_os = "macos")))]
use super::has_nonempty_env;
use super::{
    CandidateOutcome, OsAdapterAvailability, OsAdapterStatus, OsCommandCandidate, ProcessBounds, run_candidate,
    run_first_available_candidate_with_bounds,
};

const fn text_clipboard_bounds() -> ProcessBounds {
    ProcessBounds { wall_timeout: worker::TEXT_OP_TIMEOUT, idle_timeout: worker::TEXT_OP_TIMEOUT, max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) const fn binary_clipboard_bounds() -> ProcessBounds {
    ProcessBounds { wall_timeout: worker::BINARY_OP_TIMEOUT, idle_timeout: worker::BINARY_OP_TIMEOUT, max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES }
}

#[cfg(any(target_os = "macos", all(unix, not(target_os = "macos")), test))]
const MAX_PASTEBOARD_PDF_BYTES: usize = 128 * 1024 * 1024;

/// Injectable platform clipboard adapter used by `UiApp` and `EguiHumanPathDriver`.
///
/// Production desktop sessions delegate to [`SystemPlatformClipboardAdapter`], while parallel
/// human-path tests install `StubPlatformClipboardAdapter` (or a custom implementation) to
/// capture multi-flavor [`ClipboardBundle`] payloads without mutating the live OS pasteboard.
pub trait PlatformClipboardAdapter: std::fmt::Debug + Send + Sync {
    /// Write UTF-8 plain/TSV text to the platform clipboard.
    ///
    /// # Errors
    /// Returns [`UiOsError`] when the clipboard backend fails unexpectedly.
    fn write_text(&self, text: &str) -> Result<OsAdapterStatus, UiOsError>;

    /// Write a slide/document-friendly multi-flavor [`ClipboardBundle`] (`%PDF-1.7`, `TIFF`, `SVG`,
    /// `<img>`-backed `HTML`, `PNG`, `EMF`, omitting raw `<svg>` XML plain-text) to the platform clipboard.
    ///
    /// # Errors
    /// Returns [`UiOsError`] when the bundle is empty or the clipboard backend fails.
    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiOsError>;

    /// Clipboard flavors this adapter consumes when writing a figure bundle (`CB-472`).
    ///
    /// Defaults to [`ClipboardFlavors::all`] so test/mock adapters can inspect every flavor;
    /// [`SystemPlatformClipboardAdapter`] overrides this with [`ClipboardFlavors::platform_default`].
    fn preferred_flavors(&self) -> ClipboardFlavors {
        ClipboardFlavors::all()
    }

    /// Read plain UTF-8 text from the platform clipboard, if supported by the adapter.
    ///
    /// # Errors
    /// Returns [`UiOsError`] when the clipboard backend fails unexpectedly.
    fn read_text(&self) -> Result<OsAdapterStatus, UiOsError> {
        Ok(OsAdapterStatus::unavailable("platform-clipboard", "clipboard read unsupported on this adapter"))
    }

    /// Read PNG/JPEG/TIFF raster image bytes from the platform clipboard, if present.
    ///
    /// # Errors
    /// Returns [`UiOsError`] when reading clipboard image data fails unexpectedly.
    fn read_image_bytes(&self) -> Result<Option<Vec<u8>>, UiOsError> {
        Ok(None)
    }
}

/// Default platform clipboard adapter delegating to native OS pasteboard tools on desktop targets.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemPlatformClipboardAdapter;

impl PlatformClipboardAdapter for SystemPlatformClipboardAdapter {
    fn write_text(&self, text: &str) -> Result<OsAdapterStatus, UiOsError> {
        write_os_pasteboard(text)
    }

    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiOsError> {
        write_os_clipboard_bundle(bundle)
    }

    fn preferred_flavors(&self) -> ClipboardFlavors {
        ClipboardFlavors::platform_default()
    }

    fn read_text(&self) -> Result<OsAdapterStatus, UiOsError> {
        read_os_pasteboard()
    }

    fn read_image_bytes(&self) -> Result<Option<Vec<u8>>, UiOsError> {
        read_os_clipboard_image_bytes()
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
struct StubClipboardInner {
    bundles: Vec<ClipboardBundle>,
    texts: Vec<String>,
    image_bytes: Option<Vec<u8>>,
    available: bool,
}

/// Deterministic in-memory clipboard adapter stub used by `EguiHumanPathDriver` and tests
/// to capture [`ClipboardBundle`] and UTF-8 text writes with zero live OS pasteboard mutation.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone)]
pub struct StubPlatformClipboardAdapter {
    inner: std::sync::Arc<curvebook_platform::sync::RwLock<StubClipboardInner>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for StubPlatformClipboardAdapter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl StubPlatformClipboardAdapter {
    fn with_available(lock_name: &'static str, available: bool) -> Self {
        Self {
            inner: std::sync::Arc::new(curvebook_platform::sync::RwLock::named(
                lock_name,
                StubClipboardInner { available, ..StubClipboardInner::default() },
            )),
        }
    }

    /// Construct an available in-memory clipboard stub with empty capture buffers.
    #[must_use]
    pub fn new() -> Self {
        Self::with_available("ui.stub_clipboard", true)
    }

    /// Construct an in-memory clipboard stub simulating a headless environment (`available = false`)
    /// while still recording submitted payloads.
    #[must_use]
    pub fn unavailable() -> Self {
        Self::with_available("ui.stub_clipboard.unavailable", false)
    }

    /// Return all captured multi-flavor [`ClipboardBundle`] writes in submission order.
    #[must_use]
    pub fn captured_bundles(&self) -> Vec<ClipboardBundle> {
        self.inner.read_or_recover().map(|guard| guard.bundles.clone()).unwrap_or_default()
    }

    /// Return the most recently captured [`ClipboardBundle`], if any.
    #[must_use]
    pub fn last_bundle(&self) -> Option<ClipboardBundle> {
        self.inner.read_or_recover().ok().and_then(|guard| guard.bundles.last().cloned())
    }

    /// Return all captured plain-text / TSV writes in submission order.
    #[must_use]
    pub fn captured_texts(&self) -> Vec<String> {
        self.inner.read_or_recover().map(|guard| guard.texts.clone()).unwrap_or_default()
    }

    /// Return the most recently captured plain-text / TSV write, if any.
    #[must_use]
    pub fn last_text(&self) -> Option<String> {
        self.inner.read_or_recover().ok().and_then(|guard| guard.texts.last().cloned())
    }

    /// Seed plain UTF-8 / TSV text into the stub clipboard so raw `Cmd/Ctrl+V` reads it.
    pub fn seed_text(&self, text: impl Into<String>) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.image_bytes = None;
            guard.texts.push(text.into());
        }
    }

    /// Seed encoded PNG/JPEG/TIFF bytes into the stub clipboard for image paste testing.
    pub fn seed_image_bytes(&self, bytes: Vec<u8>) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.image_bytes = Some(bytes);
        }
    }

    /// Clear all captured bundle, text, and seeded image entries.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.bundles.clear();
            guard.texts.clear();
            guard.image_bytes = None;
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PlatformClipboardAdapter for StubPlatformClipboardAdapter {
    fn write_text(&self, text: &str) -> Result<OsAdapterStatus, UiOsError> {
        let mut guard = self.inner.write_or_recover().map_err(|err| UiOsError::Clipboard(err.to_string()))?;
        guard.image_bytes = None;
        guard.texts.push(text.to_owned());
        if guard.available {
            Ok(OsAdapterStatus::submitted("stub-pasteboard", format!("captured {} UTF-8 bytes", text.len())))
        } else {
            Ok(OsAdapterStatus::unavailable("stub-pasteboard", "stubbed pasteboard marked unavailable"))
        }
    }

    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiOsError> {
        let flavors = bundle.available_flavors();
        if flavors.is_empty() {
            return Err(UiOsError::Clipboard(String::from("cannot write empty clipboard bundle to pasteboard")));
        }
        let mut guard = self.inner.write_or_recover().map_err(|err| UiOsError::Clipboard(err.to_string()))?;
        guard.bundles.push(bundle.clone());
        if guard.available {
            Ok(OsAdapterStatus::submitted("stub-pasteboard", format!("captured {} pasteboard flavors ({})", flavors.len(), flavors.join(", "))))
        } else {
            Ok(OsAdapterStatus::unavailable("stub-pasteboard", "stubbed pasteboard marked unavailable"))
        }
    }

    fn read_text(&self) -> Result<OsAdapterStatus, UiOsError> {
        let guard = self.inner.read_or_recover().map_err(|err| UiOsError::Clipboard(err.to_string()))?;
        if !guard.available {
            return Ok(OsAdapterStatus::unavailable("stub-pasteboard", "stubbed pasteboard marked unavailable"));
        }
        let text = guard.texts.last().cloned();
        let len = text.as_deref().map_or(0, str::len);
        Ok(OsAdapterStatus::submitted("stub-pasteboard", format!("read {len} UTF-8 bytes")).with_text(text))
    }

    fn read_image_bytes(&self) -> Result<Option<Vec<u8>>, UiOsError> {
        let guard = self.inner.read_or_recover().map_err(|err| UiOsError::Clipboard(err.to_string()))?;
        if !guard.available {
            return Ok(None);
        }
        Ok(guard.image_bytes.clone())
    }
}

/// Write UTF-8 text (`TSV`, `SVG`, or `HTML`) to the host OS clipboard using platform tools
/// (`pbcopy` on macOS, `wl-copy`/`xclip` on Linux, `clip`/`powershell` on Windows).
///
/// Missing OS clipboard binaries or headless display environments return
/// `Ok(OsAdapterStatus { available: false, availability: OsAdapterAvailability::Unavailable, .. })`
/// without panicking.
///
/// # Errors
/// Returns [`UiOsError`] if spawning or executing an available clipboard adapter fails.
pub fn write_os_pasteboard(text: &str) -> Result<OsAdapterStatus, UiOsError> {
    let candidates = os_pasteboard_write_candidates();
    if candidates.is_empty() {
        return Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"));
    }
    let owned = text.to_owned();
    match worker::run_on_clipboard_worker(worker::TEXT_OP_TIMEOUT, "write_text", move || write_os_pasteboard_with(&candidates, &owned)) {
        Ok(result) => result,
        Err(err) => Ok(OsAdapterStatus::unavailable("os-pasteboard", err.to_string())),
    }
}

/// Write a slide/document-friendly [`ClipboardBundle`] to the native OS pasteboard without raw
/// XML `<svg>` plain-text fallback, prioritizing vector (`PDF`/`SVG`/`EMF`), high-DPI bitmap
/// (`TIFF`/`PNG`), and `<img>`-backed HTML flavors so Word, PowerPoint, Keynote, and Google Docs
/// paste rendered graphics cleanly instead of raw SVG source text (`R10.42`).
///
/// # Errors
/// Returns [`UiOsError`] if `bundle` has no populated flavors or writing to the OS pasteboard fails.
pub fn write_os_clipboard_bundle(bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiOsError> {
    let flavors = bundle.available_flavors();
    if flavors.is_empty() {
        return Err(UiOsError::Clipboard(String::from("cannot write empty clipboard bundle to OS pasteboard")));
    }
    write_os_clipboard_bundle_platform(bundle, &flavors).map_err(UiOsError::Clipboard)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn stage_optional_file(dir: &std::path::Path, filename: &str, bytes: &[u8]) -> Result<String, UiOsError> {
    if bytes.is_empty() {
        return Ok(String::new());
    }
    let path = dir.join(filename);
    curvebook_platform::write_atomic(&path, bytes)
        .map_err(|err| UiOsError::io(format!("failed to stage '{filename}'"), std::io::Error::other(err)))?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn read_linux_clipboard_binary_with_runner<F>(
    candidates: &[OsCommandCandidate],
    max_bytes: usize,
    budget: std::time::Duration,
    mut runner: F,
) -> Option<Vec<u8>>
where
    F: FnMut(&OsCommandCandidate, ProcessBounds) -> Result<CandidateOutcome, String>,
{
    let deadline = std::time::Instant::now() + budget;
    let default_bounds = ProcessBounds::default();
    for candidate in candidates {
        let now = std::time::Instant::now();
        let Some(remaining) = deadline.checked_duration_since(now) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        let bounds = ProcessBounds {
            wall_timeout: default_bounds.wall_timeout.min(remaining),
            idle_timeout: default_bounds.idle_timeout.min(remaining),
            max_output_bytes: max_bytes,
        };
        match runner(candidate, bounds) {
            Ok(CandidateOutcome::Completed(output)) if !output.stdout.is_empty() && output.stdout.len() <= max_bytes => {
                return Some(output.stdout);
            }
            Err(err) if err.contains("timed out") => {
                // Stop immediately on a wedged clipboard owner instead of stacking timeouts across candidates (`CB-1560`).
                break;
            }
            _ => {}
        }
    }
    None
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read_linux_clipboard_binary_with_deadline(candidates: &[OsCommandCandidate], max_bytes: usize, budget: std::time::Duration) -> Option<Vec<u8>> {
    read_linux_clipboard_binary_with_runner(candidates, max_bytes, budget, |candidate, bounds| run_candidate(candidate, None, bounds))
}

/// Read binary `%PDF-` bytes from the host OS clipboard when a PDF representation is available.
///
/// # Errors
/// Returns [`UiOsError`] when the clipboard lacks PDF data or the host OS backend is unavailable.
pub fn read_os_clipboard_pdf_bytes() -> Result<Vec<u8>, UiOsError> {
    #[cfg(target_os = "macos")]
    {
        match worker::run_on_clipboard_worker(worker::BINARY_OP_TIMEOUT, "read_pdf", || {
            const JXA_READ_PDF: &str = "\
ObjC.import('Foundation');
ObjC.import('AppKit');
function run(argv) {
  var outPath = argv[0];
  var pb = $.NSPasteboard.generalPasteboard;
  var data = pb.dataForType($('com.adobe.pdf'));
  if (!data || data.isNil() || Number(data.length) === 0) return 'EMPTY';
  return data.writeToFileAtomically($(outPath), true) ? String(data.length) : 'ERR';
}";
            let stage_dir = StageDirGuard::create("pb-read-pdf").map_err(UiOsError::Clipboard)?;
            let out_path = stage_dir.path().join("read.pdf");
            let candidate = OsCommandCandidate::new("/usr/bin/osascript", &["-l", "JavaScript", "-e", JXA_READ_PDF, &out_path.to_string_lossy()]);
            let CandidateOutcome::Completed(output) = run_candidate(&candidate, None, binary_clipboard_bounds()).map_err(UiOsError::Clipboard)?
            else {
                return Err(UiOsError::Clipboard(String::from("macOS osascript clipboard reader is unavailable")));
            };
            let marker = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if marker == "EMPTY" {
                return Err(UiOsError::Clipboard(String::from("OS pasteboard does not contain a `com.adobe.pdf` entry")));
            }
            if marker == "ERR" {
                return Err(UiOsError::Clipboard(String::from("failed to write pasteboard PDF bytes to staging file")));
            }
            let bytes = curvebook_platform::fs::read_regular_file_bytes(&out_path, MAX_PASTEBOARD_PDF_BYTES)
                .map_err(|err| UiOsError::io("failed to read staged pasteboard PDF", std::io::Error::other(err)))?;
            if bytes.is_empty() {
                return Err(UiOsError::Clipboard(String::from("staged pasteboard `com.adobe.pdf` entry was empty")));
            }
            Ok(bytes)
        }) {
            Ok(result) => result,
            Err(err) => Err(UiOsError::Clipboard(err.to_string())),
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut candidates = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            candidates.push(OsCommandCandidate::new("wl-paste", &["--type", "application/pdf"]));
        }
        if has_nonempty_env("DISPLAY") {
            candidates.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-t", "application/pdf", "-o"]));
        }
        if candidates.is_empty() {
            return Err(UiOsError::Clipboard(String::from("OS clipboard does not contain `application/pdf` data or no display session is active")));
        }
        match worker::run_on_clipboard_worker(worker::BINARY_OP_TIMEOUT, "read_pdf", move || {
            read_linux_clipboard_binary_with_deadline(&candidates, MAX_PASTEBOARD_PDF_BYTES, worker::BINARY_OP_TIMEOUT)
        }) {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => {
                Err(UiOsError::Clipboard(String::from("OS clipboard does not contain `application/pdf` data or no display session is active")))
            }
            Err(err) => Err(UiOsError::Clipboard(err.to_string())),
        }
    }
    #[cfg(target_os = "windows")]
    {
        Err(UiOsError::Clipboard(String::from("reading binary PDF clipboard entries is not supported on Windows without a host PDF consumer")))
    }
}

/// Read PNG, JPEG, or TIFF raster image bytes from the host OS clipboard when available (`WF-57`).
///
/// # Errors
/// Returns [`UiOsError`] only when a host clipboard backend errors unexpectedly;
/// returns `Ok(None)` when the clipboard holds no raster image or no display session is active.
pub fn read_os_clipboard_image_bytes() -> Result<Option<Vec<u8>>, UiOsError> {
    #[cfg(target_os = "macos")]
    {
        match worker::run_on_clipboard_worker(worker::BINARY_OP_TIMEOUT, "read_image", || {
            const JXA_READ_IMG: &str = "\
ObjC.import('Foundation');
ObjC.import('AppKit');
function run(argv) {
  var outPath = argv[0];
  var pb = $.NSPasteboard.generalPasteboard;
  var types = ['public.png', 'public.jpeg', 'public.tiff'];
  for (var i = 0; i < types.length; i++) {
    var data = pb.dataForType($(types[i]));
    if (data && !data.isNil() && Number(data.length) > 0) {
      return data.writeToFileAtomically($(outPath), true) ? String(data.length) : 'ERR';
    }
  }
  return 'EMPTY';
}";
            let stage_dir = StageDirGuard::create("pb-read-img").map_err(UiOsError::Clipboard)?;
            let out_path = stage_dir.path().join("clipboard-image.bin");
            let candidate = OsCommandCandidate::new("/usr/bin/osascript", &["-l", "JavaScript", "-e", JXA_READ_IMG, &out_path.to_string_lossy()]);
            let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, binary_clipboard_bounds()) else {
                return Ok(None);
            };
            let marker = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if marker == "EMPTY" || marker == "ERR" || !out_path.exists() {
                return Ok(None);
            }
            let bytes = curvebook_platform::fs::read_regular_file_bytes(&out_path, MAX_IMAGE_ASSET_BYTES)
                .map_err(|err| UiOsError::io("failed to read staged pasteboard image", std::io::Error::other(err)))?;
            Ok((!bytes.is_empty()).then_some(bytes))
        }) {
            Ok(result) => result,
            Err(_) => Ok(None),
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let candidates = linux_clipboard_image_candidates(has_nonempty_env("WAYLAND_DISPLAY"), has_nonempty_env("DISPLAY"));
        if candidates.is_empty() {
            return Ok(None);
        }
        match worker::run_on_clipboard_worker(worker::BINARY_OP_TIMEOUT, "read_image", move || {
            read_linux_clipboard_binary_with_deadline(&candidates, MAX_IMAGE_ASSET_BYTES, worker::BINARY_OP_TIMEOUT)
        }) {
            Ok(maybe_bytes) => Ok(maybe_bytes),
            Err(_) => Ok(None),
        }
    }
    #[cfg(target_os = "windows")]
    {
        match worker::run_on_clipboard_worker(worker::BINARY_OP_TIMEOUT, "read_image", || {
            let stage_dir = StageDirGuard::create("pb-read-img").map_err(UiOsError::Clipboard)?;
            let out_path = stage_dir.path().join("clipboard-image.png");
            let script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; $img = [System.Windows.Forms.Clipboard]::GetImage(); if ($null -ne $img) {{ $img.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); 'OK' }} else {{ 'EMPTY' }}",
                out_path.to_string_lossy().replace('\'', "''")
            );
            let candidate = OsCommandCandidate::new("powershell", &["-NoProfile", "-NonInteractive", "-STA", "-Command", &script]);
            let Ok(CandidateOutcome::Completed(output)) = run_candidate(&candidate, None, binary_clipboard_bounds()) else {
                return Ok(None);
            };
            let marker = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if marker != "OK" || !out_path.exists() {
                return Ok(None);
            }
            let bytes = curvebook_platform::fs::read_regular_file_bytes(&out_path, MAX_IMAGE_ASSET_BYTES)
                .map_err(|err| UiOsError::io("failed to read staged pasteboard image", std::io::Error::other(err)))?;
            Ok((!bytes.is_empty()).then_some(bytes))
        }) {
            Ok(result) => result,
            Err(_) => Ok(None),
        }
    }
}

/// Read UTF-8 plain-text payload from the host OS clipboard.
///
/// # Errors
/// Returns [`UiOsError`] if the OS clipboard adapter is unavailable or holds no UTF-8 text.
pub fn read_os_clipboard_text() -> Result<String, UiOsError> {
    let status = read_os_pasteboard()?;
    if status.availability != OsAdapterAvailability::Read {
        return Err(UiOsError::Clipboard(status.detail));
    }
    status.text.ok_or_else(|| UiOsError::Clipboard(String::from("OS clipboard returned no UTF-8 text payload")))
}

/// Read UTF-8 text from the host OS clipboard using platform tools (`pbpaste` on macOS,
/// `wl-paste`/`xclip` on Linux, `powershell Get-Clipboard` on Windows).
///
/// Missing OS clipboard binaries or headless display environments return
/// `Ok(OsAdapterStatus { available: false, availability: OsAdapterAvailability::Unavailable, .. })`
/// without panicking.
///
/// # Errors
/// Returns [`UiOsError`] if an available clipboard adapter fails, does not answer in time, or
/// returns non-UTF-8 output.
pub fn read_os_pasteboard() -> Result<OsAdapterStatus, UiOsError> {
    let candidates = os_pasteboard_read_candidates();
    if candidates.is_empty() {
        return Ok(OsAdapterStatus::unavailable("os-pasteboard", "no desktop clipboard display session is active in this environment"));
    }
    finish_text_read(worker::run_on_clipboard_worker(worker::TEXT_OP_TIMEOUT, "read_text", move || read_os_pasteboard_with(&candidates)))
}

/// A clipboard that exists but did not answer is an error, not "unavailable": callers fall back to
/// their last internal copy when the clipboard is unavailable, and that copy may be out of date.
fn finish_text_read(result: Result<Result<OsAdapterStatus, UiOsError>, worker::WorkerError>) -> Result<OsAdapterStatus, UiOsError> {
    result.unwrap_or_else(|err| Err(UiOsError::Clipboard(err.to_string())))
}

#[cfg(test)]
pub(super) fn write_os_clipboard_bundle_with(
    candidates: &[OsCommandCandidate],
    bundle: &ClipboardBundle,
    primary_text: &str,
    flavors: &[&str],
) -> Result<OsAdapterStatus, UiOsError> {
    let _ = bundle;
    if primary_text.is_empty() {
        return Ok(OsAdapterStatus::unavailable(
            "os-pasteboard",
            "no textual clipboard representation available; refusing to write placeholder text",
        ));
    }
    let mut status = write_os_pasteboard_with(candidates, primary_text)?;
    if status.available {
        status.detail = format!("wrote clipboard bundle ({}) via {}", flavors.join(", "), status.backend);
    }
    Ok(status)
}

pub(super) fn write_os_pasteboard_with(candidates: &[OsCommandCandidate], text: &str) -> Result<OsAdapterStatus, UiOsError> {
    run_first_available_candidate_with_bounds(
        candidates,
        Some(text.as_bytes()),
        text_clipboard_bounds(),
        false,
        "no OS clipboard adapter binary found on PATH",
        |candidate, output| {
            let detail = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let detail = if detail.is_empty() { format!("wrote {} bytes to OS pasteboard", text.len()) } else { detail };
            Ok(OsAdapterStatus::submitted(candidate.program.clone(), detail))
        },
    )
    .map_err(UiOsError::Clipboard)
}

pub(super) fn read_os_pasteboard_with(candidates: &[OsCommandCandidate]) -> Result<OsAdapterStatus, UiOsError> {
    run_first_available_candidate_with_bounds(
        candidates,
        None,
        text_clipboard_bounds(),
        true,
        "no OS clipboard adapter binary found on PATH",
        |candidate, output| {
            let text = String::from_utf8(output.stdout).map_err(|err| format!("OS pasteboard returned non-UTF-8 text: {err}"))?;
            let detail = format!("read {} bytes from OS pasteboard", text.len());
            Ok(OsAdapterStatus::read_ok(candidate.program.clone(), detail, Some(text)))
        },
    )
    .map_err(UiOsError::Clipboard)
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
pub(super) fn linux_clipboard_image_candidates(has_wayland: bool, has_x11: bool) -> Vec<OsCommandCandidate> {
    let mut candidates = Vec::new();
    for mime in ["image/png", "image/jpeg", "image/tiff"] {
        if has_wayland {
            candidates.push(OsCommandCandidate::new("wl-paste", &["--type", mime]));
        }
        if has_x11 {
            candidates.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-t", mime, "-o"]));
        }
    }
    candidates
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn windows_pasteboard_write_candidates() -> Vec<OsCommandCandidate> {
    vec![
        OsCommandCandidate::new(
            "powershell",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Console]::InputEncoding = [System.Text.Encoding]::UTF8; [Console]::In.ReadToEnd() | Set-Clipboard",
            ],
        ),
        OsCommandCandidate::new("clip", &[]),
    ]
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn windows_pasteboard_read_candidates() -> Vec<OsCommandCandidate> {
    vec![OsCommandCandidate::new(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Get-Clipboard -Raw"],
    )]
}

#[cfg(any(target_os = "macos", test))]
fn with_macos_utf8_pasteboard_env(candidate: OsCommandCandidate) -> OsCommandCandidate {
    // Finder-launched macOS apps have no LANG/LC_CTYPE and may carry a MacRoman
    // `__CF_USER_TEXT_ENCODING`, causing `pbcopy`/`pbpaste` to mangle Unicode such as `µM` or `α`
    // (`CB-1968`). Force UTF-8 explicitly on both tools.
    candidate.without_env("LC_ALL").without_env("__CF_USER_TEXT_ENCODING").with_env("LANG", "en_US.UTF-8").with_env("LC_CTYPE", "UTF-8")
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn macos_pasteboard_write_candidates() -> Vec<OsCommandCandidate> {
    vec![
        with_macos_utf8_pasteboard_env(OsCommandCandidate::new("pbcopy", &[])),
        with_macos_utf8_pasteboard_env(OsCommandCandidate::new("/usr/bin/pbcopy", &[])),
    ]
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn macos_pasteboard_read_candidates() -> Vec<OsCommandCandidate> {
    vec![
        with_macos_utf8_pasteboard_env(OsCommandCandidate::new("pbpaste", &[])),
        with_macos_utf8_pasteboard_env(OsCommandCandidate::new("/usr/bin/pbpaste", &[])),
    ]
}

pub(super) fn os_pasteboard_write_candidates() -> Vec<OsCommandCandidate> {
    #[cfg(target_os = "macos")]
    {
        macos_pasteboard_write_candidates()
    }
    #[cfg(target_os = "windows")]
    {
        windows_pasteboard_write_candidates()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut out = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            out.push(OsCommandCandidate::new("wl-copy", &[]));
        }
        if has_nonempty_env("DISPLAY") {
            out.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard"]));
            out.push(OsCommandCandidate::new("xsel", &["--clipboard", "--input"]));
        }
        out
    }
}

pub(super) fn os_pasteboard_read_candidates() -> Vec<OsCommandCandidate> {
    #[cfg(target_os = "macos")]
    {
        macos_pasteboard_read_candidates()
    }
    #[cfg(target_os = "windows")]
    {
        windows_pasteboard_read_candidates()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut out = Vec::new();
        if has_nonempty_env("WAYLAND_DISPLAY") {
            out.push(OsCommandCandidate::new("wl-paste", &["--no-newline"]));
        }
        if has_nonempty_env("DISPLAY") {
            out.push(OsCommandCandidate::new("xclip", &["-selection", "clipboard", "-o"]));
            out.push(OsCommandCandidate::new("xsel", &["--clipboard", "--output"]));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{finish_text_read, worker::WorkerError};
    use crate::UiOsError;

    #[test]
    fn failed_clipboard_read_is_an_error_not_an_absent_clipboard() {
        for err in [WorkerError::TimedOut { timeout: Duration::from_secs(2) }, WorkerError::Busy, WorkerError::Disconnected] {
            let expected = err.to_string();
            let read = finish_text_read(Err(err));
            assert!(matches!(&read, Err(UiOsError::Clipboard(msg)) if *msg == expected), "{expected}: {read:?}");
        }
    }

    #[test]
    fn clipboard_subprocess_bounds_align_with_worker_timeouts() {
        let text_bounds = super::text_clipboard_bounds();
        assert_eq!(text_bounds.wall_timeout, super::worker::TEXT_OP_TIMEOUT);
        assert_eq!(text_bounds.idle_timeout, super::worker::TEXT_OP_TIMEOUT);
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let bin_bounds = super::binary_clipboard_bounds();
            assert_eq!(bin_bounds.wall_timeout, super::worker::BINARY_OP_TIMEOUT);
            assert_eq!(bin_bounds.idle_timeout, super::worker::BINARY_OP_TIMEOUT);
        }
    }
}
