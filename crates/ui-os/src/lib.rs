//! OS integration adapters and bounded host font discovery for CurveBook:
//! native pasteboard multi-flavor bundles, print-spooler integration, allowlisted
//! external URL launching, and SFNT font discovery.
//!
//! Layer L6 platform-integration crate (`docs/architecture.md`).
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod error;
pub mod font_discovery;
pub mod os_integration;

pub use error::UiOsError;
pub use os_integration::PrintSpoolOutput;
pub use os_integration::{
    ClipboardBundle, ClipboardFlavors, FIGURE_CLIPBOARD_DPI, GITHUB_FEEDBACK_URL, GITHUB_ISSUES_URL, HELP_MAILTO_URL, MANUAL_BASE_URL,
    MANUAL_TOPIC_URLS, MANUAL_WEBSITE_URL, ManualTopic, ManualTopicSpec, NativeFileDialogKind, NativeFileDialogRequest, OsAdapterAvailability,
    OsAdapterStatus, PlatformClipboardAdapter, PlatformFileDialogAdapter, PlatformUrlOpener, RELEASES_WEBSITE_URL, StubPlatformFileDialogAdapter,
    SystemPlatformClipboardAdapter, SystemPlatformUrlOpener, WINDOWS_DEFAULT_APPS_URL, build_cf_html_payload, cleanup_all_stale_stage_dirs,
    discover_os_printers, open_allowlisted_external_url, open_github_issue_url, open_os_print_preview_dialog, open_os_print_preview_dialog_titled,
    open_os_print_preview_dialog_titled_with_launch, open_os_system_print_dialog_titled, read_os_clipboard_image_bytes, read_os_clipboard_pdf_bytes,
    read_os_clipboard_text, read_os_pasteboard, sanitize_filename_stem, shutdown_os_integration_workers, submit_os_print_job,
    submit_os_print_job_with_copies, submit_os_print_pdf_bytes, submit_os_print_pdf_bytes_with_copies, validate_external_url,
    validate_github_issue_url, write_os_clipboard_bundle, write_os_pasteboard,
};
#[cfg(any(test, feature = "test-support"))]
pub use os_integration::{StubPlatformClipboardAdapter, StubPlatformUrlOpener};
