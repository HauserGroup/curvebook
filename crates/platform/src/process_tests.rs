use std::ffi::OsString;

use super::{build_sanitized_env_from, local_host_fingerprint};

#[test]
fn sanitized_environment_strips_secrets_loader_vars_and_untrusted_path() {
    let fake_parent = vec![
        (OsString::from("LD_PRELOAD"), OsString::from("/tmp/evil.so")),
        (OsString::from("LD_LIBRARY_PATH"), OsString::from("/tmp/evil-lib")),
        (OsString::from("DYLD_INSERT_LIBRARIES"), OsString::from("/tmp/evil.dylib")),
        (OsString::from("DYLD_LIBRARY_PATH"), OsString::from("/tmp/evil-dyld")),
        (OsString::from("DYLD_FRAMEWORK_PATH"), OsString::from("/tmp/evil-fw")),
        (OsString::from("CURVEBOOK_CONTROL_TOKEN"), OsString::from("secret-control-token")),
        (OsString::from("AWS_SECRET_ACCESS_KEY"), OsString::from("aws-secret")),
        (OsString::from("GITHUB_TOKEN"), OsString::from("dummy-git-credential-placeholder")),
        (OsString::from("ARBITRARY_USER_VAR"), OsString::from("leaked")),
        (OsString::from("PATH"), OsString::from("/tmp/attacker-bin:/usr/bin:/bin")),
        (OsString::from("LANG"), OsString::from("en_US.UTF-8")),
        (OsString::from("TMPDIR"), OsString::from("/tmp/safe-sub")),
        (OsString::from("HOME"), OsString::from("/tmp/../escape")),
    ];
    let overrides = vec![(String::from("EXPLICIT_KEY"), String::from("explicit-val"))];
    let removals = vec![String::from("TMPDIR")];
    let env = build_sanitized_env_from(fake_parent, &overrides, &removals);

    for forbidden in [
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "DYLD_INSERT_LIBRARIES",
        "DYLD_LIBRARY_PATH",
        "DYLD_FRAMEWORK_PATH",
        "CURVEBOOK_CONTROL_TOKEN",
        "AWS_SECRET_ACCESS_KEY",
        "GITHUB_TOKEN",
        "ARBITRARY_USER_VAR",
        "TMPDIR",
        "HOME",
    ] {
        assert!(!env.iter().any(|(k, _)| k == forbidden), "forbidden variable `{forbidden}` leaked into child env: {env:?}");
    }
    let path_val = env.iter().find(|(k, _)| k.eq_ignore_ascii_case("PATH")).map(|(_, v)| v.as_str()).expect("pinned PATH present");
    assert!(!path_val.contains("attacker-bin"), "untrusted parent PATH leaked: {path_val}");
    assert!(env.iter().any(|(k, v)| k == "EXPLICIT_KEY" && v == "explicit-val"));
    #[cfg(unix)]
    {
        assert_eq!(path_val, "/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin:/run/current-system/sw/bin:/run/current-system/profile/bin");
        assert!(env.iter().any(|(k, v)| k == "LANG" && v == "en_US.UTF-8"));
    }

    let fp = local_host_fingerprint().expect("native host fingerprint");
    assert!(fp.starts_with(std::env::consts::OS));
    assert!(fp.split(':').count() >= 3);
}

#[cfg(unix)]
#[test]
fn allowlisted_parent_env_entry_preserves_safe_unix_paths_and_rejects_unsafe_values() {
    use super::allowlisted_parent_env_entry;

    for (key, val) in [
        ("TMPDIR", "/tmp/cb-work"),
        ("HOME", "/var/tmp/cb-home"),
        ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ("XAUTHORITY", "/var/tmp/cb-home/.Xauthority"),
    ] {
        assert!(allowlisted_parent_env_entry(key, val), "safe absolute path for {key}={val} must be allowlisted");
        assert!(!allowlisted_parent_env_entry(key, "relative/path"), "relative path for {key} must be rejected");
        assert!(!allowlisted_parent_env_entry(key, "/tmp/../escape"), "parent traversal for {key} must be rejected");
        assert!(!allowlisted_parent_env_entry(key, ""), "empty value for {key} must be rejected");
        assert!(!allowlisted_parent_env_entry(key, "/tmp/bad\nline"), "control char for {key} must be rejected");
    }

    let env = build_sanitized_env_from(
        [
            (OsString::from("TMPDIR"), OsString::from("/tmp/cb-work")),
            (OsString::from("HOME"), OsString::from("/var/tmp/cb-home")),
            (OsString::from("XDG_RUNTIME_DIR"), OsString::from("/run/user/1000")),
            (OsString::from("XAUTHORITY"), OsString::from("/var/tmp/cb-home/.Xauthority")),
        ],
        &[],
        &[],
    );
    for (key, expected) in [
        ("TMPDIR", "/tmp/cb-work"),
        ("HOME", "/var/tmp/cb-home"),
        ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ("XAUTHORITY", "/var/tmp/cb-home/.Xauthority"),
    ] {
        assert!(env.iter().any(|(k, v)| k == key && v == expected), "expected {key}={expected} in sanitized env, got {env:?}");
    }
}

#[test]
fn macos_utf8_locale_default_populates_finder_launch_env_and_preserves_existing_locale() {
    use super::apply_macos_utf8_locale_default;

    // Finder launches have no LANG/LC_CTYPE/LC_ALL; fallback must supply UTF-8 locale.
    let mut finder_env: Vec<(String, String)> = vec![(String::from("PATH"), String::from("/usr/bin:/bin"))];
    apply_macos_utf8_locale_default(&mut finder_env, &[]);
    assert!(finder_env.iter().any(|(k, v)| k == "LC_CTYPE" && v == "UTF-8"), "missing LC_CTYPE=UTF-8: {finder_env:?}");
    assert!(finder_env.iter().any(|(k, v)| k == "LANG" && v == "en_US.UTF-8"), "missing LANG=en_US.UTF-8: {finder_env:?}");

    // Existing explicit locale from terminal must not be overwritten.
    let mut terminal_env: Vec<(String, String)> = vec![(String::from("LANG"), String::from("de_DE.UTF-8"))];
    apply_macos_utf8_locale_default(&mut terminal_env, &[]);
    assert_eq!(terminal_env, vec![(String::from("LANG"), String::from("de_DE.UTF-8"))]);

    // Explicit env_remove must be honored.
    let mut removed_env: Vec<(String, String)> = Vec::new();
    apply_macos_utf8_locale_default(&mut removed_env, &[String::from("LANG")]);
    assert!(!removed_env.iter().any(|(k, _)| k == "LANG"));
    assert!(removed_env.iter().any(|(k, v)| k == "LC_CTYPE" && v == "UTF-8"));
}

#[cfg(unix)]
#[test]
fn wait_for_completion_keeps_child_unreaped_and_pgid_pinned_while_pipes_stay_open() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{ChildGuard, MonitorState, ProcessCommand, StreamEvent};
    use crate::{PlatformError, TimeoutKind};

    let cmd =
        ProcessCommand::new("sh").args(["-c", "sleep 10 & exit 0"]).wall_timeout(Duration::from_millis(120)).idle_timeout(Duration::from_secs(5));
    let child = cmd.spawn_child().expect("spawn parent with pipe-holding grandchild");
    let mut guard = ChildGuard::new(child);
    let (_tx, rx) = mpsc::channel::<StreamEvent>();
    let cancelled = AtomicBool::new(false);

    // Keep stdout/stderr open (`stdout_eof = false`) so the parent exits immediately while
    // the grandchild keeps pipes open: `wait_for_completion` must NOT reap `guard.child` early!
    let mut state = MonitorState::new(&cmd, false, false, true);
    let err = state.wait_for_completion(&mut guard, &rx, &cancelled).unwrap_err();
    assert!(matches!(err, PlatformError::TimedOut { kind: TimeoutKind::Wall, .. }), "unexpected err: {err:?}");
    assert!(guard.child.is_some(), "child handle must remain un-reaped while pipes are open so PID/PGID stays pinned for kill_group_and_wait");
    assert!(guard.pgid.is_some(), "pgid must remain pinned until process-group kill runs");
    guard.kill_group_and_wait();
    assert!(guard.child.is_none());
    assert!(guard.pgid.is_none());
}

#[cfg(unix)]
#[test]
fn wait_killer_bounded_returns_promptly_for_exiting_and_hanging_child() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut fast = Command::new("sh").args(["-c", "exit 0"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    assert!(super::wait_killer_bounded(&mut fast, Duration::from_secs(2)));

    let mut stuck = Command::new("sh").args(["-c", "sleep 10"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let start = Instant::now();
    assert!(!super::wait_killer_bounded(&mut stuck, Duration::from_millis(80)));
    assert!(start.elapsed() < Duration::from_secs(2), "wait_killer_bounded stalled: {:?}", start.elapsed());
    let _ = stuck.wait();
}

#[test]
fn strip_windows_verbatim_prefix_handles_drive_and_unc_paths() {
    use super::strip_windows_verbatim_prefix;

    assert_eq!(strip_windows_verbatim_prefix(r"\\?\C:\data\export.svg"), r"C:\data\export.svg");
    assert_eq!(strip_windows_verbatim_prefix(r"\\?\UNC\fileserver\share\export.svg"), r"\\fileserver\share\export.svg");
    assert_eq!(strip_windows_verbatim_prefix(r"C:\data\export.svg"), r"C:\data\export.svg");
}

#[test]
fn reveal_in_file_manager_discards_output_and_handles_windows_explorer_exit_one() {
    let tmp = std::env::temp_dir();
    let cmd = super::build_reveal_in_file_manager_command(&tmp, &tmp).expect("build reveal command");
    assert!(!cmd.capture_stdout, "reveal_in_file_manager must discard stdout so background viewers do not block");
    assert!(!cmd.capture_stderr, "reveal_in_file_manager must discard stderr so background viewers do not block");

    let ok_zero = super::ProcessOutput { status_code: Some(0), success: true, stdout: Vec::new(), stderr: Vec::new() };
    let exit_one = super::ProcessOutput { status_code: Some(1), success: false, stdout: Vec::new(), stderr: Vec::new() };
    let exit_two = super::ProcessOutput { status_code: Some(2), success: false, stdout: Vec::new(), stderr: Vec::new() };

    assert!(super::reveal_exit_succeeded(&ok_zero, false));
    assert!(super::reveal_exit_succeeded(&ok_zero, true));
    assert!(!super::reveal_exit_succeeded(&exit_one, false), "Unix exit 1 must remain an error");
    assert!(super::reveal_exit_succeeded(&exit_one, true), "Windows explorer.exe exit 1 handoff must succeed");
    assert!(!super::reveal_exit_succeeded(&exit_two, true));
}

#[test]
fn windows_system_root_validation_enforces_local_drive_roots_and_fallback() {
    use super::{allowlisted_windows_parent_env_entry, is_safe_windows_system_root, resolve_windows_system_root_from_pairs};

    for valid in [r"C:\Windows", r"D:\Windows\", "C:/Windows", "d:/WinNT/", r"C:\foo..bar", r"E:\Custom\Win_11"] {
        assert!(is_safe_windows_system_root(valid), "expected safe Windows SystemRoot `{valid}`");
        assert!(allowlisted_windows_parent_env_entry("SystemRoot", valid), "SystemRoot={valid} must be allowlisted");
        assert!(allowlisted_windows_parent_env_entry("WINDIR", valid), "WINDIR={valid} must be allowlisted");
        assert!(allowlisted_windows_parent_env_entry("systemroot", valid), "case-insensitive systemroot={valid} must be allowlisted");
    }

    let overlong = format!(r"C:\{}", "a".repeat(258));
    assert_eq!(overlong.len(), 261);
    let max_len_ok = format!(r"C:\{}", "a".repeat(257));
    assert_eq!(max_len_ok.len(), 260);
    assert!(is_safe_windows_system_root(&max_len_ok));

    for invalid in [
        "",
        r"C:",
        r"C:\",
        "C:/",
        r"C:\\\",
        r"C:Windows",
        r"1:\Windows",
        r"\\host\share",
        r"\\host\share\Windows",
        r"\\?\C:\Windows",
        r"C:\Windows\..\Evil",
        r"C:\Windows/../Evil",
        r"C:\..",
        r#"C:\Windows" /c calc"#,
        r"C:\Windows;D:\Attacker",
        r"C:\Windows\foo:stream",
        "C:\\Windows\nEvil",
        "C:\\Windows\0Evil",
        overlong.as_str(),
    ] {
        assert!(!is_safe_windows_system_root(invalid), "expected unsafe Windows SystemRoot `{invalid}` to be rejected");
        assert!(!allowlisted_windows_parent_env_entry("SystemRoot", invalid), "SystemRoot={invalid} must be rejected");
        assert!(!allowlisted_windows_parent_env_entry("WINDIR", invalid), "WINDIR={invalid} must be rejected");
    }

    // Other allowlisted Windows variables continue using scalar validation.
    assert!(allowlisted_windows_parent_env_entry("TEMP", r"C:\Temp\CurveBook"));
    assert!(!allowlisted_windows_parent_env_entry("ARBITRARY_VAR", "value"));

    // Valid SystemRoot wins and trims trailing slashes.
    let ok_root = resolve_windows_system_root_from_pairs(&[
        (String::from("SystemRoot"), String::from(r"D:\Windows\")),
        (String::from("WINDIR"), String::from(r"E:\Fallback")),
    ]);
    assert_eq!(ok_root, r"D:\Windows");

    // Poisoned SystemRoot falls back to valid WINDIR.
    let fallback_windir = resolve_windows_system_root_from_pairs(&[
        (String::from("SystemRoot"), String::from(r"\\attacker\share")),
        (String::from("WINDIR"), String::from("E:/Windows/")),
    ]);
    assert_eq!(fallback_windir, "E:/Windows");

    // Both poisoned fall back to `C:\Windows`.
    let fallback_default = resolve_windows_system_root_from_pairs(&[
        (String::from("SystemRoot"), String::from(r"C:\Windows;C:\Evil")),
        (String::from("WINDIR"), String::from(r"C:\")),
    ]);
    assert_eq!(fallback_default, r"C:\Windows");
}

#[test]
fn windows_explorer_raw_arg_handles_spaces_commas_unc_roots_and_rejects_unsafe_chars() {
    use super::{ProcessArg, build_windows_reveal_command, format_windows_explorer_raw_arg};
    use crate::PlatformError;

    // File path with spaces: `/select,` stays outside quotes so explorer.exe parses the switch.
    assert_eq!(
        format_windows_explorer_raw_arg(r"C:\Users\Jane Doe\OneDrive - Lab\fig.png", false).expect("file with spaces"),
        r#"/select,"C:\Users\Jane Doe\OneDrive - Lab\fig.png""#,
    );

    // File path with commas: quotes prevent explorer.exe from splitting on `,`.
    assert_eq!(format_windows_explorer_raw_arg(r"C:\data\plate_1,2,3.svg", false).expect("file with commas"), r#"/select,"C:\data\plate_1,2,3.svg""#,);

    // Verbatim UNC path with spaces and commas.
    assert_eq!(
        format_windows_explorer_raw_arg(r"\\?\UNC\server\share\my folder\fig 1,2.png", false).expect("UNC verbatim file"),
        r#"/select,"\\server\share\my folder\fig 1,2.png""#,
    );

    // Verbatim local drive path with spaces.
    assert_eq!(
        format_windows_explorer_raw_arg(r"\\?\C:\Users\Jane Doe\fig.png", false).expect("verbatim drive file"),
        r#"/select,"C:\Users\Jane Doe\fig.png""#,
    );

    // Directory path with spaces (with and without trailing backslash).
    assert_eq!(
        format_windows_explorer_raw_arg(r"C:\Users\Jane Doe\OneDrive - Lab", true).expect("dir with spaces"),
        r#""C:\Users\Jane Doe\OneDrive - Lab""#,
    );
    assert_eq!(
        format_windows_explorer_raw_arg(r"C:\Users\Jane Doe\OneDrive - Lab\", true).expect("dir with trailing slash"),
        r#""C:\Users\Jane Doe\OneDrive - Lab""#,
    );

    // Directory path with commas and no spaces.
    assert_eq!(format_windows_explorer_raw_arg(r"C:\data\run_1,2", true).expect("dir with commas"), r#""C:\data\run_1,2""#,);

    // Drive roots stay unquoted so trailing `\` never precedes a closing `"`.
    assert_eq!(format_windows_explorer_raw_arg(r"C:\", true).expect("drive root"), r"C:\");
    assert_eq!(format_windows_explorer_raw_arg(r"\\?\C:\", true).expect("verbatim drive root"), r"C:\");
    assert_eq!(format_windows_explorer_raw_arg(r"D:\\\", true).expect("multi-slash drive root"), r"D:\");

    // Command builder attaches the formatted string as a raw Windows argument.
    let cmd = build_windows_reveal_command(r"\\?\UNC\server\share\my folder\fig 1,2.png", false).expect("build explorer cmd");
    assert_eq!(cmd.program, "explorer.exe");
    assert_eq!(cmd.args, vec![ProcessArg::Raw(String::from(r#"/select,"\\server\share\my folder\fig 1,2.png""#))]);

    // Reject embedded double quotes, NUL, CR, LF, and empty paths.
    for bad in [
        r#"C:\Users\bad"name\fig.png"#,
        "C:\\Users\\bad\0name\\fig.png",
        "C:\\Users\\bad\rname\\fig.png",
        "C:\\Users\\bad\nname\\fig.png",
        "",
        r"\\?\",
    ] {
        for is_dir in [false, true] {
            let err = format_windows_explorer_raw_arg(bad, is_dir).unwrap_err();
            assert!(matches!(err, PlatformError::InvalidPath { .. }), "expected InvalidPath for `{bad:?}` (is_dir={is_dir}), got {err:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn gap_04_01_discard_output_does_not_enforce_idle_timeout_and_respects_wall_timeout() {
    use std::time::{Duration, Instant};

    use super::ProcessCommand;
    use crate::{PlatformError, TimeoutKind};

    // With `discard_output()`, zero bytes can ever arrive on stdout/stderr, so `idle_timeout`
    // must NOT truncate `wall_timeout` while a launcher is still running.
    let ok = ProcessCommand::new("sh")
        .args(["-c", "sleep 0.25"])
        .wall_timeout(Duration::from_secs(3))
        .idle_timeout(Duration::from_millis(60))
        .discard_output()
        .run()
        .expect("discard_output must not fire idle timeout before wall timeout");
    assert!(ok.success);

    // `wall_timeout` still terminates a hung `discard_output()` child promptly.
    let wall_start = Instant::now();
    let err = ProcessCommand::new("sh")
        .args(["-c", "sleep 5"])
        .wall_timeout(Duration::from_millis(120))
        .idle_timeout(Duration::from_millis(40))
        .discard_output()
        .run()
        .unwrap_err();
    assert!(matches!(err, PlatformError::TimedOut { kind: TimeoutKind::Wall, limit_ms: 120, .. }), "unexpected err: {err:?}");
    assert!(wall_start.elapsed() < Duration::from_secs(2));
}

#[cfg(unix)]
#[test]
fn gap_04_02_child_guard_clears_pgid_on_disarm_and_windows_reap_policy() {
    use std::time::{Duration, Instant};

    use super::ChildGuard;

    let child = std::process::Command::new("sh")
        .args(["-c", "exit 0"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn short-lived child");
    let mut guard = ChildGuard::new(child);
    assert!(guard.pgid.is_some());
    // Simulate Windows post-reap guard policy: clearing pgid prevents signaling a reused PID.
    guard.clear_pgid_after_reap(true);
    assert!(guard.pgid.is_none());
    let deadline = Instant::now() + Duration::from_secs(2);
    while guard.try_wait().expect("try_wait").is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    guard.disarm();
    assert!(guard.pgid.is_none());
}

#[cfg(unix)]
#[test]
fn discard_output_launcher_with_background_child_returns_promptly() {
    use std::time::{Duration, Instant};

    use super::ProcessCommand;

    // Simulates `xdg-open` spawning a background file manager that inherits stdio:
    // with `discard_output()`, stdio is `/dev/null` so the launcher exits immediately
    // instead of waiting for pipe EOF and hitting wall timeout.
    let start = Instant::now();
    let out = ProcessCommand::new("sh")
        .args(["-c", "(sleep 0.4) & exit 0"])
        .discard_output()
        .wall_timeout(Duration::from_secs(3))
        .idle_timeout(Duration::from_secs(3))
        .run()
        .expect("launcher with discard_output must succeed immediately");
    assert!(out.success);
    assert!(start.elapsed() < Duration::from_millis(300), "discard_output launcher waited on background child: {:?}", start.elapsed());
}
