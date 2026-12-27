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
