#![forbid(unsafe_code)]

//! macOS AppKit window chrome helpers (`NSWindow::setDocumentEdited:`).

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
