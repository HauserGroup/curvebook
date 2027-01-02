#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! Safe macOS `NSAppleEventManager` bridge for Finder double-click, **Open With**, Dock drop
//! (`kAEOpenDocuments` / `'odoc'`), and Dock › Quit (`kAEQuitApplication`) (`R30.9`), plus
//! AppKit window chrome helpers (`NSWindow::setDocumentEdited:`).
//!
//! Uses the audited `fmv-macos-events` crate on macOS so `curvebook` keeps `#![forbid(unsafe_code)]`
//! without replacing `winit`'s `NSApplicationDelegate`. On non-macOS targets this module provides
//! a zero-cost no-op stub so callers stay free of scattered `#[cfg]` blocks.

/// Sync the macOS native window unsaved-changes indicator dot (`NSWindow::setDocumentEdited:`)
/// for the active main or key window. No-op on non-macOS platforms or off the main thread.
pub fn sync_macos_window_document_edited(dirty: bool) {
    #[cfg(target_os = "macos")]
    {
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return;
        };
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        if let Some(window) = app.mainWindow().or_else(|| app.keyWindow()) {
            window.setDocumentEdited(dirty);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = dirty;
    }
}

#[cfg(any(target_os = "macos", test))]
use std::path::PathBuf;

/// Result of draining buffered macOS Apple events into CurveBook's host open-file queue.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AppleEventDrainOutcome {
    /// Number of document paths or `file://` URLs enqueued into [`crate::os_open_file`].
    pub enqueued_files: usize,
    /// Whether a `kAEQuitApplication` (Dock › Quit or macOS logout/shutdown) event was received.
    pub quit_requested: bool,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AppleEvent {
    OpenPaths(Vec<PathBuf>),
    OpenUrl(String),
    Quit,
}

#[cfg(any(target_os = "macos", test))]
fn is_file_url_scheme(raw: &str) -> bool {
    raw.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn route_apple_events_into<F>(events: impl IntoIterator<Item = AppleEvent>, mut enqueue_paths: F) -> AppleEventDrainOutcome
where
    F: FnMut(Vec<PathBuf>) -> usize,
{
    let mut outcome = AppleEventDrainOutcome::default();
    for event in events {
        match event {
            AppleEvent::OpenPaths(paths) => {
                outcome.enqueued_files = outcome.enqueued_files.saturating_add(enqueue_paths(paths));
            }
            AppleEvent::OpenUrl(url) => {
                // Only accept `file://` URLs from `GURL` events so non-file schemes or bare
                // strings are never interpreted as relative filesystem paths.
                if is_file_url_scheme(&url)
                    && let Some(path) = crate::os_open_file::parse_os_open_file_url(&url)
                {
                    outcome.enqueued_files = outcome.enqueued_files.saturating_add(enqueue_paths(vec![path]));
                }
            }
            AppleEvent::Quit => {
                outcome.quit_requested = true;
            }
        }
    }
    outcome
}

/// Main-thread macOS Apple Event registration guard and inbox handle.
///
/// Dropping this bridge unregisters the `NSAppleEventManager` handlers and `NSApplication`
/// will-finish-launching observer.
#[cfg(target_os = "macos")]
pub struct MacOsAppleEventBridge {
    _registration: fmv_macos_events::Registration,
    inbox: fmv_macos_events::Inbox,
}

#[cfg(target_os = "macos")]
impl MacOsAppleEventBridge {
    /// Install `NSAppleEventManager` handlers for `kAEOpenDocuments` (`'odoc'`), `kAEGetURL`, and
    /// `kAEQuitApplication` (`'quit'`).
    ///
    /// Call on the macOS AppKit main thread immediately **before** `eframe::run_native` starts so
    /// cold-launch Finder double-click events are captured ahead of frame 1. Returns `None` if
    /// invoked off the main thread instead of panicking.
    #[must_use]
    pub fn install() -> Option<Self> {
        if objc2::MainThreadMarker::new().is_none() {
            crate::startup_log::log_line("macos.apple_events", "skipped NSAppleEventManager install: not on AppKit main thread");
            return None;
        }
        let (registration, inbox) = fmv_macos_events::Registration::install();
        inbox.set_wake(|| {
            crate::os_open_file::raise_and_wake_os_open_file_window();
        });
        Some(Self { _registration: registration, inbox })
    }

    /// Drain all buffered Apple events into CurveBook's process-wide [`crate::os_open_file`] queue
    /// and report whether a `kAEQuitApplication` event arrived.
    #[must_use]
    pub fn drain_into_host(&self) -> AppleEventDrainOutcome {
        let raw_events = self.inbox.drain();
        if raw_events.is_empty() {
            return AppleEventDrainOutcome::default();
        }
        let mapped = raw_events.into_iter().filter_map(|ev| match ev {
            fmv_macos_events::Event::Open(paths) => Some(AppleEvent::OpenPaths(paths)),
            fmv_macos_events::Event::Url(url) => Some(AppleEvent::OpenUrl(url)),
            fmv_macos_events::Event::Quit => Some(AppleEvent::Quit),
            _ => None,
        });
        route_apple_events_into(mapped, crate::os_open_file::enqueue_os_open_files)
    }
}

/// Zero-cost non-macOS stub for [`MacOsAppleEventBridge`].
#[cfg(not(target_os = "macos"))]
pub struct MacOsAppleEventBridge;

#[cfg(not(target_os = "macos"))]
impl MacOsAppleEventBridge {
    /// Non-macOS no-op: returns `None`.
    #[must_use]
    pub const fn install() -> Option<Self> {
        None
    }

    /// Non-macOS no-op: returns an empty [`AppleEventDrainOutcome`].
    #[must_use]
    pub const fn drain_into_host(&self) -> AppleEventDrainOutcome {
        AppleEventDrainOutcome { enqueued_files: 0, quit_requested: false }
    }
}

/// Bring CurveBook to the foreground when a macOS Dock › Quit (`kAEQuitApplication`) hits the
/// unsaved-changes confirmation modal while the app is hidden or minimized behind other apps.
pub fn activate_for_unsaved_quit_prompt() {
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        app.unhide(None);
        for window in app.windows().to_vec() {
            if window.isMiniaturized() {
                window.deminiaturize(None);
                window.makeKeyAndOrderFront(None);
            }
        }
        // `-[NSApplication activate]` only exists on macOS 14 and later; sending it on the older
        // releases CurveBook still supports raises an unrecognized-selector exception.
        if objc2::available!(macos = 14.0) {
            app.activate();
        } else {
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
        if !app.isActive() {
            let _ = app.requestUserAttention(NSRequestUserAttentionType::CriticalRequest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_open_file::OsOpenFileQueue;

    #[test]
    fn route_apple_events_enqueues_open_paths_and_file_urls_and_rejects_non_file_gurls() {
        let mut queue = OsOpenFileQueue::new();
        let outcome = route_apple_events_into(
            [
                AppleEvent::OpenPaths(vec![PathBuf::from("/lab/cold-launch.curvebook"), PathBuf::from("/lab/plate%20data.pzfx")]),
                AppleEvent::OpenUrl(String::from("file:///lab/My%20Experiment.prism")),
                AppleEvent::OpenUrl(String::from("FILE://localhost/lab/caf%C3%A9.curvebook")),
                AppleEvent::OpenUrl(String::from("https://example.com/ignored.curvebook")),
                AppleEvent::OpenUrl(String::from("mailto:scientist@example.org")),
                AppleEvent::OpenUrl(String::from("relative/not-a-file-url.curvebook")),
                AppleEvent::OpenUrl(String::from("file://remote.example/share/blocked.curvebook")),
                AppleEvent::Quit,
            ],
            |paths| queue.enqueue_paths(paths),
        );

        assert_eq!(outcome, AppleEventDrainOutcome { enqueued_files: 4, quit_requested: true });
        assert_eq!(
            queue.drain_all(),
            vec![
                PathBuf::from("/lab/cold-launch.curvebook"),
                PathBuf::from("/lab/plate%20data.pzfx"),
                PathBuf::from("/lab/My Experiment.prism"),
                PathBuf::from("/lab/café.curvebook"),
            ]
        );
    }

    #[test]
    fn route_apple_events_reports_no_quit_when_only_open_events_arrive() {
        let mut queue = OsOpenFileQueue::new();
        let outcome =
            route_apple_events_into([AppleEvent::OpenPaths(vec![PathBuf::from("/lab/warm.curvebook")])], |paths| queue.enqueue_paths(paths));
        assert_eq!(outcome, AppleEventDrainOutcome { enqueued_files: 1, quit_requested: false });
        assert_eq!(queue.drain_all(), vec![PathBuf::from("/lab/warm.curvebook")]);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn non_macos_stub_is_a_safe_noop() {
        assert!(MacOsAppleEventBridge::install().is_none());
        let stub = MacOsAppleEventBridge;
        assert_eq!(stub.drain_into_host(), AppleEventDrainOutcome::default());
        activate_for_unsaved_quit_prompt();
    }
}
