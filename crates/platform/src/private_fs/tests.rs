use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::unix::is_single_user_private_group_in_tables;
use super::*;

const USER_SID: &str = "S-1-5-21-3623811015-3361044348-30300820-1013";
const OTHER_USER_SID: &str = "S-1-5-21-3623811015-3361044348-30300820-1014";

#[test]
fn parse_whoami_csv_accepts_standard_and_bom_output() {
    let standard = format!("\"DESKTOP-LAB\\alice\",\"{USER_SID}\"\r\n");
    assert_eq!(parse_whoami_user_sid_csv(&standard), Ok(USER_SID.to_owned()));

    let with_bom = format!("\u{feff}\"DOMAIN\\bob \"\"quoted\"\"\",\"{USER_SID}\"\n");
    assert_eq!(parse_whoami_user_sid_csv(&with_bom), Ok(USER_SID.to_owned()));
}

#[test]
fn parse_whoami_csv_rejects_empty_and_malformed_rows() {
    assert!(parse_whoami_user_sid_csv("").is_err());
    assert!(parse_whoami_user_sid_csv("   \r\n").is_err());
    assert!(parse_whoami_user_sid_csv("\"only-one-col\"").is_err());
    assert!(parse_whoami_user_sid_csv("\"DESKTOP\\alice\",\"NOT-A-SID\"").is_err());
    assert!(parse_whoami_user_sid_csv("\"DESKTOP\\alice\",\"S-2-5-18\"").is_err());
    assert!(parse_whoami_user_sid_csv("\"DESKTOP\\alice\",\"S-1-5\"").is_err());
    assert!(parse_whoami_user_sid_csv("\"unterminated").is_err());
}

#[test]
fn validate_sddl_accepts_standard_appdata_dir_and_elevated_owner() {
    let appdata = format!("O:{USER_SID}G:S-1-5-21-1-2-3-513D:AI(A;OICIID;FA;;;SY)(A;OICIID;FA;;;BA)(A;OICIID;FA;;;{USER_SID})");
    assert_eq!(validate_windows_private_sddl(&appdata, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));
    assert_eq!(validate_windows_private_sddl(&appdata, USER_SID, WindowsPrivateObjectKind::TokenFileRead), Ok(()));

    let elevated = format!("O:BAG:S-1-5-21-1-2-3-513D:PAI(A;OICI;FA;;;{USER_SID})(A;OICI;FA;;;S-1-5-18)(A;OICI;FA;;;S-1-5-32-544)(A;;FR;;;OW)");
    assert_eq!(validate_windows_private_sddl(&elevated, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));

    // Built-in local Administrator (RID -500, e.g. GitHub Actions runneradmin) is abbreviated
    // as `LA` by ConvertSecurityDescriptorToStringSecurityDescriptorW.
    let local_admin_sid = "S-1-5-21-305700462-3032579219-2959144209-500";
    let local_admin_dir = "O:LAG:S-1-5-21-305700462-3032579219-2959144209-513D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;LA)";
    assert_eq!(validate_windows_private_sddl(local_admin_dir, local_admin_sid, WindowsPrivateObjectKind::Directory), Ok(()));
    let local_admin_token = "O:LAG:S-1-5-21-305700462-3032579219-2959144209-513D:P(A;;FA;;;LA)";
    assert_eq!(validate_windows_private_sddl(local_admin_token, local_admin_sid, WindowsPrivateObjectKind::TokenFileCreated), Ok(()));
    assert_eq!(validate_windows_private_sddl(local_admin_token, local_admin_sid, WindowsPrivateObjectKind::TokenFileRead), Ok(()));
}

#[test]
fn validate_sddl_accepts_icacls_protected_token_file() {
    let protected = format!("O:{USER_SID}G:S-1-5-21-1-2-3-513D:P(A;;FA;;;{USER_SID})");
    assert_eq!(validate_windows_private_sddl(&protected, USER_SID, WindowsPrivateObjectKind::TokenFileCreated), Ok(()));
    assert_eq!(validate_windows_private_sddl(&protected, USER_SID, WindowsPrivateObjectKind::TokenFileRead), Ok(()));
}

#[test]
fn build_windows_private_dacl_sddl_formats_dir_and_file_and_rejects_invalid_sids() {
    let dir_sddl = sddl::build_windows_private_dacl_sddl(USER_SID, true).unwrap();
    assert_eq!(dir_sddl, format!("D:P(A;OICI;FA;;;{USER_SID})"));

    let file_sddl = sddl::build_windows_private_dacl_sddl(USER_SID, false).unwrap();
    assert_eq!(file_sddl, format!("D:P(A;;FA;;;{USER_SID})"));

    // Lowercase `s-1-...` SID is normalized to uppercase.
    let lower_sid = USER_SID.to_ascii_lowercase();
    assert_eq!(sddl::build_windows_private_dacl_sddl(&lower_sid, false).unwrap(), file_sddl);

    for bad_sid in ["", "   ", "NOT-A-SID", "S-2-5-18", "S-1-5", "S-1-5-21-1)(A;;FA;;;WD)", " S-1-5-21-1-2-3-1000 "] {
        assert!(
            matches!(sddl::build_windows_private_dacl_sddl(bad_sid, true), Err(WindowsAclError::InvalidSid { .. })),
            "expected InvalidSid for `{bad_sid}` (dir)"
        );
        assert!(
            matches!(sddl::build_windows_private_dacl_sddl(bad_sid, false), Err(WindowsAclError::InvalidSid { .. })),
            "expected InvalidSid for `{bad_sid}` (file)"
        );
        assert!(!sddl::is_valid_user_sid(bad_sid), "is_valid_user_sid must reject `{bad_sid}`");
    }
    assert!(sddl::is_valid_user_sid(USER_SID));
}

#[test]
fn build_windows_private_dacl_sddl_round_trips_through_validator() {
    let dir_dacl = sddl::build_windows_private_dacl_sddl(USER_SID, true).unwrap();
    let dir_full = format!("O:{USER_SID}G:{USER_SID}{dir_dacl}");
    assert_eq!(validate_windows_private_sddl(&dir_full, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));
    assert!(validate_windows_private_sddl(&dir_full, OTHER_USER_SID, WindowsPrivateObjectKind::Directory).is_err());

    let file_dacl = sddl::build_windows_private_dacl_sddl(USER_SID, false).unwrap();
    let file_full = format!("O:{USER_SID}G:{USER_SID}{file_dacl}");
    assert_eq!(validate_windows_private_sddl(&file_full, USER_SID, WindowsPrivateObjectKind::TokenFileCreated), Ok(()));
    assert_eq!(validate_windows_private_sddl(&file_full, USER_SID, WindowsPrivateObjectKind::TokenFileRead), Ok(()));
    assert!(validate_windows_private_sddl(&file_full, OTHER_USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());
    assert!(validate_windows_private_sddl(&file_full, OTHER_USER_SID, WindowsPrivateObjectKind::TokenFileRead).is_err());
}

#[test]
fn validate_sddl_rejects_untrusted_trustees() {
    for trustee in ["BU", "S-1-5-32-545", "WD", "S-1-1-0", "AU", "IU", "AN", "BG", "AC", OTHER_USER_SID, "DU"] {
        let sddl = format!("O:{USER_SID}D:PAI(A;OICI;FA;;;{USER_SID})(A;OICI;FR;;;{trustee})");
        let err = validate_windows_private_sddl(&sddl, USER_SID, WindowsPrivateObjectKind::Directory).unwrap_err();
        assert!(err.to_string().contains(trustee), "expected error mentioning `{trustee}`, got `{err}`");
    }
}

#[test]
fn validate_sddl_rejects_untrusted_owner_missing_dacl_and_no_access_control() {
    let bad_owner = format!("O:{OTHER_USER_SID}D:P(A;;FA;;;{USER_SID})");
    assert!(validate_windows_private_sddl(&bad_owner, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

    let missing_dacl = format!("O:{USER_SID}G:BA");
    assert!(validate_windows_private_sddl(&missing_dacl, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

    let null_dacl = format!("O:{USER_SID}D:NO_ACCESS_CONTROL");
    assert!(validate_windows_private_sddl(&null_dacl, USER_SID, WindowsPrivateObjectKind::Directory).is_err());
}

#[test]
fn validate_sddl_handles_creator_owner_io_rules() {
    let dir_with_io = format!("O:{USER_SID}D:AI(A;OICI;FA;;;{USER_SID})(A;OICIIO;GA;;;CO)");
    assert_eq!(validate_windows_private_sddl(&dir_with_io, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));
    assert!(validate_windows_private_sddl(&dir_with_io, USER_SID, WindowsPrivateObjectKind::TokenFileRead).is_err());
    assert!(validate_windows_private_sddl(&dir_with_io, USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());

    let dir_without_io = format!("O:{USER_SID}D:AI(A;OICI;FA;;;{USER_SID})(A;OICI;GA;;;CO)");
    assert!(validate_windows_private_sddl(&dir_without_io, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

    let dir_sid_with_io = format!("O:{USER_SID}D:AI(A;OICI;FA;;;{USER_SID})(A;OICIIO;GA;;;S-1-3-0)");
    assert_eq!(validate_windows_private_sddl(&dir_sid_with_io, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));
}

#[test]
fn validate_sddl_enforces_token_file_created_protection_and_no_inherited_aces() {
    let unprotected = format!("O:{USER_SID}D:AI(A;;FA;;;{USER_SID})");
    assert!(validate_windows_private_sddl(&unprotected, USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());

    let inherited_ace = format!("O:{USER_SID}D:P(A;ID;FA;;;{USER_SID})");
    assert!(validate_windows_private_sddl(&inherited_ace, USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());

    let deny_only = format!("O:{USER_SID}D:P(D;;FA;;;WD)");
    assert!(validate_windows_private_sddl(&deny_only, USER_SID, WindowsPrivateObjectKind::TokenFileCreated).is_err());
}

#[test]
fn validate_sddl_inspects_conditional_and_object_allow_aces() {
    let cond_bad = format!("O:{USER_SID}D:P(A;;FA;;;{USER_SID})(XA;;FR;;;WD;(WIN://SYSAPPID Contains \"x\"))");
    assert!(validate_windows_private_sddl(&cond_bad, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

    let cond_ok = format!("O:{USER_SID}D:P(XA;;FA;;;{USER_SID};(WIN://SYSAPPID Contains \"x\"))");
    assert_eq!(validate_windows_private_sddl(&cond_ok, USER_SID, WindowsPrivateObjectKind::Directory), Ok(()));

    let cond_unclosed = format!("O:{USER_SID}D:P(XA;;FA;;;{USER_SID};(WIN://SYSAPPID Contains \"x\")");
    let unclosed_err = validate_windows_private_sddl(&cond_unclosed, USER_SID, WindowsPrivateObjectKind::Directory).unwrap_err();
    assert!(unclosed_err.to_string().contains("unclosed"), "expected unclosed parenthesis error, got `{unclosed_err}`");

    let empty_type = format!("O:{USER_SID}D:P(;OICI;FA;;;{USER_SID})");
    assert!(validate_windows_private_sddl(&empty_type, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

    let empty_trustee = format!("O:{USER_SID}D:P(A;;FA;;;{USER_SID})(A;OICI;FA;;;)");
    assert!(validate_windows_private_sddl(&empty_trustee, USER_SID, WindowsPrivateObjectKind::Directory).is_err());

    let obj_bad = format!("O:{USER_SID}D:P(A;;FA;;;{USER_SID})(OA;;FR;;;BU)");
    assert!(validate_windows_private_sddl(&obj_bad, USER_SID, WindowsPrivateObjectKind::Directory).is_err());
}

#[test]
fn control_token_file_path_formats_expected_name() {
    assert_eq!(control_token_file_path(Path::new("/tmp/cb"), 8080), PathBuf::from("/tmp/cb/control-8080.token"));
}

#[test]
fn single_user_private_group_table_checks() {
    let passwd_upg = "root:x:0:0:root:/root:/bin/bash\nalice:x:1000:1000:Alice:/home/alice:/bin/bash\nbob:x:1001:1001:Bob:/home/bob:/bin/bash\n";
    let group_upg = "root:x:0:\nalice:x:1000:\nbob:x:1001:\n";
    assert!(is_single_user_private_group_in_tables(1000, 1000, passwd_upg, group_upg));

    // Explicit self-membership in /etc/group is still single-user.
    let group_self = "alice:x:1000:alice\n";
    assert!(is_single_user_private_group_in_tables(1000, 1000, passwd_upg, group_self));

    // Shared group with another member in /etc/group must be rejected.
    let group_shared_member = "alice:x:1000:alice,bob\n";
    assert!(!is_single_user_private_group_in_tables(1000, 1000, passwd_upg, group_shared_member));

    // Shared primary group (e.g. `users` or `staff`) in /etc/passwd must be rejected.
    let passwd_shared = "alice:x:1000:100:Alice:/home/alice:/bin/bash\nbob:x:1001:100:Bob:/home/bob:/bin/bash\n";
    let group_users = "users:x:100:\n";
    assert!(!is_single_user_private_group_in_tables(1000, 100, passwd_shared, group_users));

    // Missing group entry fails closed.
    assert!(!is_single_user_private_group_in_tables(1000, 1000, passwd_upg, "root:x:0:\n"));
}

#[cfg(unix)]
mod unix_tests {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::super::unix::{
        ensure_private_secret_dir_unix_with_hook, is_unix_single_user_private_group, read_private_secret_file_unix, verify_unix_dir_checked,
    };
    use super::*;

    fn unique_test_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::temp_dir().join(format!("cb-private-fs-{tag}-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    #[test]
    fn write_and_read_round_trip_sets_0700_and_0600() {
        let root = unique_test_dir("roundtrip");
        let token_dir = root.join("nested").join("cfg");
        let token_path = control_token_file_path(&token_dir, 9123);

        write_private_secret_file(&token_path, b"secret-token-value").unwrap();

        let dir_mode = std::fs::symlink_metadata(&token_dir).unwrap().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        let file_mode = std::fs::symlink_metadata(&token_path).unwrap().mode() & 0o777;
        assert_eq!(file_mode, 0o600);

        assert_eq!(read_private_secret_file(&token_path, 128).unwrap(), Some(b"secret-token-value".to_vec()));
        assert_eq!(read_private_secret_file(&control_token_file_path(&token_dir, 9999), 128).unwrap(), None);

        // Auto-sweep removes aged dead-PID sibling temp files on secret write.
        let dead_pid = {
            let mut child = std::process::Command::new("sh")
                .args(["-c", "exit 0"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let pid = child.id();
            let _ = child.wait();
            pid
        };
        let sweep_dir = root.join("sweep-cfg");
        ensure_private_secret_dir(&sweep_dir).unwrap();
        let stale_tmp = sweep_dir.join(format!(".control-8080.token.tmp.{dead_pid}.1"));
        std::fs::write(&stale_tmp, b"orphaned").unwrap();
        let aged = std::time::SystemTime::now() - crate::fs::DEFAULT_STALE_TEMP_MAX_AGE - std::time::Duration::from_secs(60);
        std::fs::OpenOptions::new().write(true).open(&stale_tmp).unwrap().set_modified(aged).unwrap();
        write_private_secret_file(&control_token_file_path(&sweep_dir, 9125), b"fresh-secret").unwrap();
        assert!(!stale_tmp.exists(), "write_private_secret_file must auto-sweep stale temp siblings");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_symlink_dir_and_symlink_token_file() {
        let root = unique_test_dir("symlink");
        let real_dir = root.join("real");
        std::fs::create_dir(&real_dir).unwrap();
        std::fs::set_permissions(&real_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link_dir = root.join("link-dir");
        symlink(&real_dir, &link_dir).unwrap();

        assert!(verify_private_secret_dir(&link_dir, "config dir", true).is_err());
        assert!(ensure_private_secret_dir(&link_dir).is_err());

        let real_file = real_dir.join("real.token");
        std::fs::write(&real_file, b"abc").unwrap();
        std::fs::set_permissions(&real_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link_file = real_dir.join("control-8080.token");
        symlink(&real_file, &link_file).unwrap();

        assert!(write_private_secret_file(&link_file, b"new-secret").is_err());
        assert!(read_private_secret_file(&link_file, 128).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_permissive_dir_and_file_modes() {
        let root = unique_test_dir("permissive");
        let open_dir = root.join("open-dir");
        std::fs::create_dir(&open_dir).unwrap();
        std::fs::set_permissions(&open_dir, std::fs::Permissions::from_mode(0o775)).unwrap();

        assert!(verify_private_secret_dir(&open_dir, "config dir", true).is_err());
        assert!(ensure_private_secret_dir(&open_dir).is_err());

        let private_dir = root.join("private-dir");
        ensure_private_secret_dir(&private_dir).unwrap();
        let token_path = control_token_file_path(&private_dir, 4040);
        write_private_secret_file(&token_path, b"tok").unwrap();
        std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o644)).unwrap();

        assert!(read_private_secret_file(&token_path, 128).is_err());

        std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(matches!(read_private_secret_file(&token_path, 2), Err(PlatformError::FileTooLarge { .. })));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_control_token_dir_respects_precedence() {
        let root = unique_test_dir("resolve");
        let explicit = root.join("explicit");
        let xdg = root.join("xdg");
        std::fs::create_dir(&xdg).unwrap();
        std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o700)).unwrap();
        let home = root.join("home");

        let resolved_explicit = resolve_control_token_dir_with_env(&|k| match k {
            "CURVEBOOK_CONFIG_DIR" => Some(explicit.as_os_str().to_os_string()),
            "XDG_CONFIG_HOME" => Some(xdg.as_os_str().to_os_string()),
            "HOME" => Some(home.as_os_str().to_os_string()),
            _ => None,
        })
        .unwrap();
        assert_eq!(resolved_explicit, ControlTokenDir { path: explicit, is_implicit_home: false });

        let resolved_home = resolve_control_token_dir_with_env(&|k| match k {
            "HOME" => Some(home.as_os_str().to_os_string()),
            _ => None,
        })
        .unwrap();
        assert!(resolved_home.is_implicit_home);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ensure_private_secret_dir_unix_verifies_already_exists_races_and_rolls_back() {
        let root = unique_test_dir("unix-race-verify");

        // 1. Existing intermediate symlink or permissive ancestor is rejected before creating child.
        let real_other = root.join("real_other");
        std::fs::create_dir(&real_other).unwrap();
        std::fs::set_permissions(&real_other, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link_mid = root.join("link_mid");
        symlink(&real_other, &link_mid).unwrap();
        assert!(matches!(ensure_private_secret_dir(&link_mid.join("leaf")), Err(PlatformError::InvalidPath { .. })));
        assert!(!real_other.join("leaf").exists());

        let open_mid = root.join("open_mid");
        std::fs::create_dir(&open_mid).unwrap();
        std::fs::set_permissions(&open_mid, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(ensure_private_secret_dir(&open_mid.join("leaf")), Err(PlatformError::InvalidPath { .. })));
        assert!(!open_mid.join("leaf").exists());

        // 1b. User-owned 0o775 existing parent: allowed when its group is the user's single-user
        // private group (standard Linux UPG umask 0002), creating the missing child strictly
        // 0o700; refused with nothing created under a shared group (macOS `staff`).
        let upg_mid = root.join("upg_mid");
        std::fs::create_dir(&upg_mid).unwrap();
        std::fs::set_permissions(&upg_mid, std::fs::Permissions::from_mode(0o775)).unwrap();
        let upg_leaf = upg_mid.join("nested").join("leaf");
        let upg_gid = std::fs::symlink_metadata(&upg_mid).unwrap().gid();
        if is_unix_single_user_private_group(current_unix_uid().unwrap(), upg_gid) {
            ensure_private_secret_dir(&upg_leaf).unwrap();
            assert_eq!(std::fs::symlink_metadata(upg_mid.join("nested")).unwrap().mode() & 0o777, 0o700);
            assert_eq!(std::fs::symlink_metadata(&upg_leaf).unwrap().mode() & 0o777, 0o700);
        } else {
            assert!(matches!(ensure_private_secret_dir(&upg_leaf), Err(PlatformError::InvalidPath { .. })));
            assert!(!upg_mid.join("nested").exists());
        }

        // 2. Deterministic AlreadyExists race loser: symlink planted at intermediate component is rejected.
        let target_sym = root.join("race_sym").join("mid").join("leaf");
        let mid_sym = root.join("race_sym").join("mid");
        let err_sym = ensure_private_secret_dir_unix_with_hook(&target_sym, &mut |dir| {
            if dir == mid_sym {
                let _ = symlink(&real_other, dir);
            }
        })
        .unwrap_err();
        assert!(matches!(err_sym, PlatformError::InvalidPath { .. }));
        assert!(!real_other.join("leaf").exists());

        // 3. Deterministic AlreadyExists race loser: permissive 0o777 dir at intermediate component is rejected.
        let target_perm = root.join("race_perm").join("mid").join("leaf");
        let mid_perm = root.join("race_perm").join("mid");
        let err_perm = ensure_private_secret_dir_unix_with_hook(&target_perm, &mut |dir| {
            if dir == mid_perm {
                let _ = std::fs::create_dir(dir);
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o777));
            }
        })
        .unwrap_err();
        assert!(matches!(err_perm, PlatformError::InvalidPath { .. }));
        assert!(!target_perm.exists());

        // 4. Deterministic AlreadyExists race loser: valid 0o700 dir passes and continues cleanly.
        let target_ok = root.join("race_ok").join("mid").join("leaf");
        let mid_ok = root.join("race_ok").join("mid");
        ensure_private_secret_dir_unix_with_hook(&target_ok, &mut |dir| {
            if dir == mid_ok {
                let _ = std::fs::create_dir(dir);
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
            }
        })
        .unwrap();
        assert_eq!(std::fs::symlink_metadata(&target_ok).unwrap().mode() & 0o777, 0o700);

        // 5. Mid-creation failure rolls back newly created empty parent directories without touching `root`.
        let target_rb = root.join("rb_parent").join("rb_child");
        let rb_parent = root.join("rb_parent");
        let rb_child = root.join("rb_parent").join("rb_child");
        let err_rb = ensure_private_secret_dir_unix_with_hook(&target_rb, &mut |dir| {
            if dir == rb_child {
                let _ = std::fs::set_permissions(&rb_parent, std::fs::Permissions::from_mode(0o500));
            }
        })
        .unwrap_err();
        assert!(matches!(err_rb, PlatformError::Io { .. }));
        // Restore write permission if rollback couldn't remove read-only parent (Unix allows removing an empty 0o500 dir from writable `root`!).
        assert!(!rb_parent.exists(), "rollback must remove newly created empty parent directory");
        assert!(root.exists(), "existing ancestor root must be preserved");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn verify_unix_dir_checked_isolates_mode_masks_and_single_fault_guards() {
        let root = unique_test_dir("unix-dir-checked");
        let uid = current_unix_uid().unwrap();

        // Missing directory: allowed only when must_exist == false.
        let missing = root.join("does-not-exist");
        assert_eq!(verify_unix_dir_checked(&missing, uid, "secret dir", false, 0o077), Ok(()));
        let (perm_denied, missing_err) = verify_unix_dir_checked(&missing, uid, "secret dir", true, 0o077).unwrap_err();
        assert!(!perm_denied);
        assert!(matches!(missing_err, PlatformError::Io { .. }));

        // Non-NotFound inspection error (PermissionDenied inside 0o000 parent) must fail even when must_exist == false.
        let locked_parent = root.join("locked-parent");
        std::fs::create_dir(&locked_parent).unwrap();
        std::fs::set_permissions(&locked_parent, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore_locked = std::mem::DropGuard::new(&locked_parent, |path| {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
        });
        if std::fs::read_dir(&locked_parent).is_err() {
            let unsearchable_child = locked_parent.join("child");
            let locked_res = verify_unix_dir_checked(&unsearchable_child, uid, "secret dir", false, 0o077);
            let (is_perm_denied, locked_err) = locked_res.unwrap_err();
            assert!(is_perm_denied, "PermissionDenied must set is_perm_denied=true");
            assert!(matches!(locked_err, PlatformError::Io { .. }));
        }
        drop(_restore_locked);

        // Regular file (non-symlink, non-directory) is rejected.
        let regular_file = root.join("not-a-dir");
        std::fs::write(&regular_file, b"x").unwrap();
        std::fs::set_permissions(&regular_file, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (file_perm, file_err) = verify_unix_dir_checked(&regular_file, uid, "secret dir", true, 0o077).unwrap_err();
        assert!(!file_perm);
        assert!(matches!(file_err, PlatformError::InvalidPath { .. }));

        // Mode-mask checks: 0o077 vs 0o002 vs 0o022.
        let dir = root.join("mode-dir");
        std::fs::create_dir(&dir).unwrap();

        // Wrong UID check.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (uid_perm, uid_err) = verify_unix_dir_checked(&dir, uid.wrapping_add(1), "secret dir", true, 0o077).unwrap_err();
        assert!(!uid_perm);
        assert!(matches!(uid_err, PlatformError::InvalidPath { .. }));

        // 0o700 passes all masks.
        assert_eq!(verify_unix_dir_checked(&dir, uid, "secret dir", true, 0o077), Ok(()));

        // 0o750 (group-readable, not world-writable): rejected under 0o077 with "must be private 0700", allowed under 0o002 and 0o022.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o750)).unwrap();
        assert_eq!(verify_unix_dir_checked(&dir, uid, "secret dir", true, 0o002), Ok(()));
        assert_eq!(verify_unix_dir_checked(&dir, uid, "secret dir", true, 0o022), Ok(()));
        let (perm_077, err_077) = verify_unix_dir_checked(&dir, uid, "secret dir", true, 0o077).unwrap_err();
        assert!(!perm_077);
        assert!(err_077.to_string().contains("must be private 0700"), "expected 0o077 message, got `{err_077}`");

        // 0o775 (group-writable, not world-writable): allowed under 0o002, rejected under 0o022.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert_eq!(verify_unix_dir_checked(&dir, uid, "secret dir", true, 0o002), Ok(()));
        let (perm_022, err_022) = verify_unix_dir_checked(&dir, uid, "secret dir", true, 0o022).unwrap_err();
        assert!(!perm_022);
        assert!(err_022.to_string().contains("must not be group/world-writable"), "expected 0o022 message, got `{err_022}`");

        // 0o777 (world-writable): rejected under 0o002 with "must not be world-writable".
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        let (perm_002, err_002) = verify_unix_dir_checked(&dir, uid, "secret dir", true, 0o002).unwrap_err();
        assert!(!perm_002);
        assert!(err_002.to_string().contains("must not be world-writable"), "expected 0o002 message, got `{err_002}`");

        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn read_private_secret_file_unix_isolates_single_fault_guards() {
        let root = unique_test_dir("unix-read-secret");

        // Non-NotFound metadata error (PermissionDenied inside 0o000 parent) must return Io error, not Ok(None).
        let locked = root.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let _restore_locked = std::mem::DropGuard::new(&locked, |path| {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
        });
        if std::fs::read_dir(&locked).is_err() {
            let locked_res = read_private_secret_file_unix(&locked.join("control.token"), 128);
            assert!(matches!(locked_res, Err(PlatformError::Io { .. })));
        }
        drop(_restore_locked);

        // Non-regular, non-symlink entry (0o600 directory) is rejected at the pre-open file-type guard.
        let fake_dir = root.join("dir-as-token");
        std::fs::create_dir(&fake_dir).unwrap();
        std::fs::set_permissions(&fake_dir, std::fs::Permissions::from_mode(0o600)).unwrap();
        let dir_err = read_private_secret_file_unix(&fake_dir, 128).unwrap_err();
        std::fs::set_permissions(&fake_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            matches!(dir_err, PlatformError::InvalidPath { ref reason } if reason.contains("refusing unsafe symlink or non-regular")),
            "expected pre-open non-regular rejection, got {dir_err:?}"
        );

        // Exact-size boundary: len == max_bytes succeeds; len == max_bytes + 1 fails with FileTooLarge.
        let token = root.join("exact.token");
        std::fs::write(&token, b"abcd").unwrap();
        std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_private_secret_file_unix(&token, 4).unwrap(), Some(b"abcd".to_vec()));
        let too_large = read_private_secret_file_unix(&token, 3).unwrap_err();
        assert!(matches!(too_large, PlatformError::FileTooLarge { actual_bytes: Some(4), limit_bytes: 3, .. }));

        // Group-readable (0o640) and world-readable (0o604) files are rejected.
        for bad_mode in [0o640, 0o604] {
            std::fs::set_permissions(&token, std::fs::Permissions::from_mode(bad_mode)).unwrap();
            let err = read_private_secret_file_unix(&token, 128).unwrap_err();
            assert!(
                matches!(err, PlatformError::InvalidPath { ref reason } if reason.contains("group/world permissions")),
                "mode {bad_mode:04o} should fail with group/world permissions error, got {err:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(windows)]
mod windows_tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::super::windows::query_windows_sddl;
    use super::*;
    use crate::process::ProcessCommand;

    fn unique_test_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::temp_dir().join(format!("cb-private-fs-{tag}-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn windows_private_dir_and_token_file_enforce_acl() {
        let root = unique_test_dir("win-acl");
        let private_dir = root.join("private");
        let token_path = control_token_file_path(&private_dir, 9124);

        write_private_secret_file(&token_path, b"windows-secret-token").unwrap();

        let sid = current_windows_user_sid().unwrap();
        let sddl = query_windows_sddl(&token_path, "token").unwrap();
        assert_eq!(validate_windows_private_sddl(&sddl, &sid, WindowsPrivateObjectKind::TokenFileCreated), Ok(()));
        assert_eq!(verify_private_secret_dir(&private_dir, "config dir", true), Ok(()));
        assert_eq!(read_private_secret_file(&token_path, 128).unwrap(), Some(b"windows-secret-token".to_vec()));

        // Shared directory granting Builtin Users (S-1-5-32-545) RX must be rejected without modifying its ACL.
        let shared_dir = root.join("shared");
        std::fs::create_dir_all(&shared_dir).unwrap();
        let shared_str = shared_dir.to_str().unwrap();
        let grant_out = ProcessCommand::new("icacls").args([shared_str, "/grant", "*S-1-5-32-545:(OI)(CI)(RX)"]).run().unwrap();
        assert!(grant_out.success, "icacls grant failed: {}", String::from_utf8_lossy(&grant_out.stderr));

        assert!(verify_private_secret_dir(&shared_dir, "shared dir", true).is_err());
        assert!(ensure_private_secret_dir(&shared_dir).is_err());
        assert!(write_private_secret_file(&control_token_file_path(&shared_dir, 9125), b"nope").is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn control_token_parent_dir_normalizes_bare_relative_filename_to_dot() {
    assert_eq!(control_token_parent_dir(Path::new("control.token")), Path::new("."));
    assert_eq!(control_token_parent_dir(Path::new("./control.token")), Path::new("."));
    assert_eq!(control_token_parent_dir(Path::new("subdir/control.token")), Path::new("subdir"));
}

#[test]
fn cache_ok_only_retries_after_transient_error_and_caches_success() {
    let cell: OnceLock<u32> = OnceLock::new();
    let mut calls = 0u32;

    let first: Result<u32, &'static str> = cache_ok_only(&cell, || {
        calls += 1;
        Err("transient failure")
    });
    assert_eq!(first, Err("transient failure"));
    assert_eq!(calls, 1);
    assert!(cell.get().is_none(), "transient errors must not be latched in OnceLock");

    let second: Result<u32, &'static str> = cache_ok_only(&cell, || {
        calls += 1;
        Ok(42)
    });
    assert_eq!(second, Ok(42));
    assert_eq!(calls, 2);

    let third: Result<u32, &'static str> = cache_ok_only(&cell, || {
        calls += 1;
        Ok(99)
    });
    assert_eq!(third, Ok(42));
    assert_eq!(calls, 2, "cached Ok value must be reused without re-running resolver");
}

#[test]
fn map_secret_file_open_error_maps_not_found_and_unix_eloop() {
    let path = Path::new("/tmp/control-token");
    let not_found = std::io::Error::from(ErrorKind::NotFound);
    assert_eq!(map_secret_file_open_error(path, &not_found).expect("NotFound maps to Ok(None)"), None);

    let perm_denied = std::io::Error::from(ErrorKind::PermissionDenied);
    assert!(matches!(map_secret_file_open_error(path, &perm_denied), Err(PlatformError::Io { .. })));

    #[cfg(unix)]
    {
        use std::fs::OpenOptions;
        use std::os::unix::fs::{OpenOptionsExt as _, symlink};
        let dir = std::env::temp_dir().join(format!("cb-private-fs-eloop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target");
        let link = dir.join("link");
        std::fs::write(&target, b"x").unwrap();
        symlink(&target, &link).unwrap();
        let nofollow = crate::fs::unix_o_nofollow().expect("O_NOFOLLOW defined on Unix");
        let err = OpenOptions::new().read(true).custom_flags(nofollow).open(&link).unwrap_err();
        assert!(
            matches!(map_secret_file_open_error(&link, &err), Err(PlatformError::InvalidPath { .. })),
            "Unix ELOOP from O_NOFOLLOW must map to InvalidPath, got {:?}",
            map_secret_file_open_error(&link, &err)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
