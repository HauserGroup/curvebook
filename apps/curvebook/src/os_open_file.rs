#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! Cross-platform bounded OS open-file URL parser and FIFO intake queue (Finder double-click,
//! macOS Open With, Dock drop, and cold/warm launch handoff) (`R30.4`).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::OnceLock;

use curvebook_platform::sync::Mutex;

/// Upper bound on queued OS open-file requests buffered before the desktop host drains them.
pub const MAX_PENDING_OS_OPEN_FILES: usize = 128;

fn decode_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn strip_file_url_scheme(raw: &str) -> Option<&str> {
    let prefix = raw.get(..7)?;
    if prefix.eq_ignore_ascii_case("file://") { raw.get(7..) } else { None }
}

fn percent_decode_file_url_path(encoded: &str) -> Option<String> {
    let src = encoded.as_bytes();
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0usize;
    while let Some(&b) = src.get(i) {
        if b == b'%' {
            let hi = decode_hex_nibble(*src.get(i + 1)?)?;
            let lo = decode_hex_nibble(*src.get(i + 2)?)?;
            let decoded = (hi << 4) | lo;
            if decoded == 0 {
                return None;
            }
            out.push(decoded);
            i += 3;
        } else {
            if b == 0 {
                return None;
            }
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn normalize_decoded_file_url_path(decoded: String, is_windows: bool) -> PathBuf {
    if is_windows {
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3
            && bytes.first() == Some(&b'/')
            && bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(2) == Some(&b':')
            && let Some(stripped) = decoded.strip_prefix('/')
        {
            return PathBuf::from(stripped);
        }
    }
    PathBuf::from(decoded)
}

/// Parse an OS open-file payload (either a `file://` URL from macOS `application:openURLs:` or a
/// direct filesystem path from `application:openFile:`) into a validated [`PathBuf`].
///
/// Rejects empty strings, embedded NUL bytes (literal or `%00`), non-`file://` URL schemes,
/// non-`localhost` remote `file://` authorities, and malformed percent-encodings.
#[must_use]
pub fn parse_os_open_file_url(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    if let Some(after_scheme) = strip_file_url_scheme(raw) {
        let without_fragment = after_scheme.split_once('#').map_or(after_scheme, |(head, _)| head);
        let without_query = without_fragment.split_once('?').map_or(without_fragment, |(head, _)| head);
        let encoded_path = if without_query.starts_with('/') {
            without_query.to_owned()
        } else {
            let (authority, path_tail) = without_query.split_once('/')?;
            if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
                return None;
            }
            format!("/{path_tail}")
        };
        let decoded = percent_decode_file_url_path(&encoded_path)?;
        if decoded.is_empty() || decoded.contains('\0') {
            return None;
        }
        return Some(normalize_decoded_file_url_path(decoded, cfg!(windows)));
    }
    if raw.contains("://") {
        return None;
    }
    Some(PathBuf::from(raw))
}

/// Bounded FIFO queue of OS open-file paths (Finder double-click, macOS Open With, Dock drop)
/// shared between cold-launch startup buffering and warm-launch active-window routing (`R30.4`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OsOpenFileQueue {
    pending: VecDeque<PathBuf>,
}

impl OsOpenFileQueue {
    /// Construct an empty open-file queue.
    #[must_use]
    pub const fn new() -> Self {
        Self { pending: VecDeque::new() }
    }

    /// Number of queued paths awaiting host consumption.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether no open-file paths are queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Enqueue one filesystem path if non-empty and within [`MAX_PENDING_OS_OPEN_FILES`].
    pub fn enqueue_path(&mut self, path: PathBuf) -> bool {
        if path.as_os_str().is_empty() || self.pending.len() >= MAX_PENDING_OS_OPEN_FILES {
            return false;
        }
        self.pending.push_back(path);
        true
    }

    /// Enqueue a batch of filesystem paths, returning how many were accepted.
    pub fn enqueue_paths<I: IntoIterator<Item = PathBuf>>(&mut self, paths: I) -> usize {
        let mut accepted = 0usize;
        for path in paths {
            if self.enqueue_path(path) {
                accepted += 1;
            }
        }
        accepted
    }

    /// Parse and enqueue one `file://` URL or filesystem path string.
    pub fn enqueue_file_url(&mut self, raw: &str) -> bool {
        let Some(path) = parse_os_open_file_url(raw) else {
            return false;
        };
        self.enqueue_path(path)
    }

    /// Parse and enqueue a batch of `file://` URLs or filesystem path strings.
    pub fn enqueue_file_urls<'a, I: IntoIterator<Item = &'a str>>(&mut self, urls: I) -> usize {
        let mut accepted = 0usize;
        for raw in urls {
            if self.enqueue_file_url(raw) {
                accepted += 1;
            }
        }
        accepted
    }

    /// Pop the oldest queued path.
    pub fn pop_front(&mut self) -> Option<PathBuf> {
        self.pending.pop_front()
    }

    /// Re-insert unconsumed paths at the front of the queue in their original FIFO order,
    /// preserving any newer paths queued behind them up to [`MAX_PENDING_OS_OPEN_FILES`] (`CB-1971`).
    pub fn prepend_paths(&mut self, paths: Vec<PathBuf>) {
        let existing = std::mem::take(&mut self.pending);
        for path in paths.into_iter().chain(existing) {
            if !self.enqueue_path(path) {
                break;
            }
        }
    }

    /// Drain all queued paths in FIFO order.
    pub fn drain_all(&mut self) -> Vec<PathBuf> {
        self.pending.drain(..).collect()
    }
}

static OS_OPEN_FILE_QUEUE: OnceLock<Mutex<OsOpenFileQueue>> = OnceLock::new();
static OS_OPEN_FILE_REPAINT_CTX: OnceLock<Mutex<Option<eframe::egui::Context>>> = OnceLock::new();

fn wake_os_open_file_repaint_ctx() {
    if let Some(slot) = OS_OPEN_FILE_REPAINT_CTX.get()
        && let Ok(guard) = slot.lock()
        && let Some(ref ctx) = *guard
    {
        ctx.request_repaint();
    }
}

/// Unminimize, focus, and wake the live `egui` desktop window (used after single-instance file handoff).
pub fn raise_and_wake_os_open_file_window() {
    if let Some(slot) = OS_OPEN_FILE_REPAINT_CTX.get()
        && let Ok(guard) = slot.lock()
        && let Some(ref ctx) = *guard
    {
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }
}

/// Queue filesystem paths received from OS open-document events (cold or warm launch) and wake
/// any live `egui` window loop so the desktop host drains them immediately (`R30.4`).
pub fn enqueue_os_open_files<I: IntoIterator<Item = PathBuf>>(paths: I) -> usize {
    let queue = OS_OPEN_FILE_QUEUE.get_or_init(|| Mutex::named("os_open_file.queue", OsOpenFileQueue::new()));
    let accepted = queue.lock().map(|mut guard| guard.enqueue_paths(paths)).unwrap_or(0);
    if accepted > 0 {
        wake_os_open_file_repaint_ctx();
    }
    accepted
}

/// Parse and queue `file://` URLs or direct paths received from OS open-document events and wake
/// any live `egui` window loop (`R30.4`).
pub fn enqueue_os_open_file_urls<'a, I: IntoIterator<Item = &'a str>>(urls: I) -> usize {
    let queue = OS_OPEN_FILE_QUEUE.get_or_init(|| Mutex::named("os_open_file.queue", OsOpenFileQueue::new()));
    let accepted = queue.lock().map(|mut guard| guard.enqueue_file_urls(urls)).unwrap_or(0);
    if accepted > 0 {
        wake_os_open_file_repaint_ctx();
    }
    accepted
}

/// Drain all pending process-wide OS open-file paths in FIFO order (`R30.4`).
#[must_use]
pub fn drain_pending_os_open_files() -> Vec<PathBuf> {
    let Some(queue) = OS_OPEN_FILE_QUEUE.get() else {
        return Vec::new();
    };
    queue.lock().map(|mut guard| guard.drain_all()).unwrap_or_default()
}

/// Register the live `egui::Context` used to wake an idle desktop window when warm-launch OS
/// open-file events arrive, and immediately request a repaint if cold-launch paths are already queued.
pub fn install_os_open_file_repaint_ctx(ctx: eframe::egui::Context) {
    let slot = OS_OPEN_FILE_REPAINT_CTX.get_or_init(|| Mutex::named("os_open_file.repaint_ctx", None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(ctx.clone());
    }
    let has_pending = OS_OPEN_FILE_QUEUE.get().and_then(|q| q.lock().ok().map(|g| !g.is_empty())).unwrap_or(false);
    if has_pending {
        ctx.request_repaint();
    }
}

/// Clear the registered live `egui::Context` on desktop window shutdown.
pub fn clear_os_open_file_repaint_ctx() {
    if let Some(slot) = OS_OPEN_FILE_REPAINT_CTX.get()
        && let Ok(mut guard) = slot.lock()
    {
        *guard = None;
    }
}

/// Canonical entry point for macOS `NSApplicationDelegate` open-document callbacks
/// (`application:openURLs:`, `application:openFile:`, `application:openFiles:`) (`R30.4` / `CB-183`).
///
/// # Native macOS Delegate Binding Note (`#![forbid(unsafe_code)]`)
/// `winit 0.30.13` and `eframe 0.37` do not install an `NSApplicationDelegate` for open-document
/// AppleEvents, and registering an `objc2` `NSApplicationDelegate` subclass (`define_class!` +
/// `unsafe impl NSApplicationDelegate`) requires `unsafe`, which is forbidden workspace-wide by
/// `AGENTS.md` (`#![forbid(unsafe_code)]`). Until an upstream safe crate/winit hook is available
/// or an explicit maintainer FFI exception is approved for macOS, this function provides the
/// complete, tested intake seam into the cold-launch startup queue and warm-launch window router.
pub fn handle_macos_delegate_open_urls<'a, I: IntoIterator<Item = &'a str>>(urls: I) -> usize {
    enqueue_os_open_file_urls(urls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_open_file_url_parser_decodes_valid_urls_and_rejects_hostile_inputs() {
        assert_eq!(parse_os_open_file_url("file:///lab/projects/My%20Project.curvebook"), Some(PathBuf::from("/lab/projects/My Project.curvebook")));
        assert_eq!(
            parse_os_open_file_url("file://localhost/lab/projects/caf%C3%A9.curvebook?ignored=1#frag"),
            Some(PathBuf::from("/lab/projects/café.curvebook"))
        );
        assert_eq!(parse_os_open_file_url("FILE:///lab/projects/upper.curvebook"), Some(PathBuf::from("/lab/projects/upper.curvebook")));
        assert_eq!(
            parse_os_open_file_url("/lab/projects/direct-open-file.curvebook"),
            Some(PathBuf::from("/lab/projects/direct-open-file.curvebook"))
        );

        // Security & malformed URL rejections.
        assert_eq!(parse_os_open_file_url(""), None);
        assert_eq!(parse_os_open_file_url("https://example.com/project.curvebook"), None);
        assert_eq!(parse_os_open_file_url("file://remote.example/share/project.curvebook"), None);
        assert_eq!(parse_os_open_file_url("file:///lab/projects/a%00b.curvebook"), None);
        assert_eq!(parse_os_open_file_url("/lab/projects/a\0b.curvebook"), None);
        assert_eq!(parse_os_open_file_url("file:///lab/projects/bad%ZZ.curvebook"), None);
        assert_eq!(parse_os_open_file_url("file:///lab/projects/truncated%2"), None);
    }

    #[test]
    fn windows_drive_file_url_strips_leading_slash_only_on_windows() {
        assert_eq!(
            normalize_decoded_file_url_path(String::from("/C:/Lab/Projects/proj.curvebook"), true),
            PathBuf::from("C:/Lab/Projects/proj.curvebook")
        );
        assert_eq!(normalize_decoded_file_url_path(String::from("/d:/Data/test.curvebook"), true), PathBuf::from("d:/Data/test.curvebook"));
        assert_eq!(
            normalize_decoded_file_url_path(String::from("/C:/Lab/Projects/proj.curvebook"), false),
            PathBuf::from("/C:/Lab/Projects/proj.curvebook")
        );
        assert_eq!(
            normalize_decoded_file_url_path(String::from("/lab/projects/test.curvebook"), true),
            PathBuf::from("/lab/projects/test.curvebook")
        );
    }

    #[test]
    fn os_open_file_queue_preserves_fifo_order_and_enforces_capacity_cap() {
        let mut queue = OsOpenFileQueue::new();
        assert!(queue.is_empty());
        assert!(!queue.enqueue_path(PathBuf::new()));
        assert_eq!(
            queue.enqueue_file_urls(["file:///tmp/first%20proj.curvebook", "https://evil.example/ignored.curvebook", "/tmp/second.curvebook"]),
            2
        );
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.pop_front(), Some(PathBuf::from("/tmp/first proj.curvebook")));
        assert_eq!(queue.drain_all(), vec![PathBuf::from("/tmp/second.curvebook")]);
        assert!(queue.is_empty());

        for idx in 0..(MAX_PENDING_OS_OPEN_FILES + 10) {
            let accepted = queue.enqueue_path(PathBuf::from(format!("/tmp/p_{idx}.curvebook")));
            assert_eq!(accepted, idx < MAX_PENDING_OS_OPEN_FILES);
        }
        assert_eq!(queue.len(), MAX_PENDING_OS_OPEN_FILES);
    }
}
