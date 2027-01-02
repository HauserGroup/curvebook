#![forbid(unsafe_code)]

//! Desktop host event loop, multi-window runtime, HiDPI Retina backing store coordination,
//! OS chrome/menu dispatch, IME text composition, trackpad gesture inertia, file drop routing,
//! clipboard pasteboard integration, isolated crash-recovery journals, and JSONL playback.

mod dialog_dirs;
mod error;
mod file_names;
mod file_ops;
mod kept_recovery;
mod recovery;
mod runtime;
mod runtime_clipboard;
mod runtime_events;
mod session;
mod types;

#[cfg(test)]
mod tests;

pub use curvebook_ui_egui::control_io::host_routing::{
    HostCommandRoute as DesktopCommandRoute, HostDialogOpener as DesktopDialogOpener, match_routed_host_shortcut as match_routed_desktop_shortcut,
    resolve_host_command_route as resolve_desktop_command_route,
};
pub use curvebook_ui_egui::os_integration::{
    NativeFileDialogKind, NativeFileDialogRequest, PlatformClipboardAdapter as OsClipboardAdapter,
    PlatformFileDialogAdapter as NativeFileDialogAdapter, StubPlatformFileDialogAdapter as StubNativeFileDialogAdapter,
};
pub use dialog_dirs::{
    DIALOG_DIRECTORIES_PREF_KEY, DialogDirRole, DialogDirectoryPreferences, MAX_DIALOG_DIR_PATH_BYTES, classify_dialog_dir_role,
    extract_dialog_directories_from_preferences_extra, resolve_existing_non_symlink_dir, write_dialog_directories_to_preferences_extra,
};
pub use error::DesktopHostError;
pub use file_ops::{
    DEFAULT_TEMPLATE_FILE_NAME, NATIVE_IMAGE_FILE_EXTENSIONS, NATIVE_OPEN_FILE_EXTENSIONS, NATIVE_TEMPLATE_FILE_EXTENSIONS, StartupImportWarnings,
    execute_native_import_at_path, execute_native_import_at_path_with_params, menu_action_triggers_native_file_dialog,
    native_import_replaces_project_file_path, open_document_from_files, open_document_from_files_with_warnings,
};
#[cfg(test)]
pub(crate) use file_ops::{export_entry_is_occupied_in_dir, plan_all_tables_export_names_in_dir};
pub use kept_recovery::{
    KeptRecoveryWorkEntry, MAX_KEPT_RECOVERY_AGE_MS, MAX_KEPT_RECOVERY_ENTRIES, prune_kept_recovery_work, prune_kept_recovery_work_with,
    scan_kept_recovery_work, scan_kept_recovery_work_with,
};
pub use recovery::{
    CONCURRENT_OPEN_NOTICE_PREFIX, DEFAULT_IDLE_LEASE_RENEW_INTERVAL, LeaseKeepaliveRegistry, OpenedRecoverySession,
    allocate_fresh_isolated_journal_dir, claim_isolated_journal_dir, current_epoch_ms, default_recovery_ttl_ms, dir_has_active_lease,
    dir_has_kept_recovery_snapshot, dir_has_unrecovered_crash, ensure_private_recovery_root, find_stale_recovery_dirs,
    format_recovery_failure_warning, open_dir_with_policy_safe_recovery, open_fresh_journal_for_seeded_session, open_or_isolate_recovery_dir,
    prune_empty_recovery_dirs, prune_empty_recovery_dirs_with,
};
pub use runtime::DesktopHostRuntime;
pub use session::DesktopWindowSession;
pub(crate) use session::{command_may_mutate_for_background_guard, intent_may_mutate_session_for_host, is_pure_ui_command};
pub use types::{
    CloseDisposition, ControlFrameKind, DesktopEventOutcome, DesktopFrameOutput, DesktopHostConfig, DesktopHostEvent, DesktopMenuChromeState,
    DesktopMenuItem, DesktopMenuNode, DesktopMenuSection, DesktopPrefFingerprint, DesktopWindowId, LiveControlFrameOutput, MenuChromeMode,
    build_control_reauth_line, capture_desktop_pref_fingerprint, classify_control_frame, parse_theme_mode,
};
