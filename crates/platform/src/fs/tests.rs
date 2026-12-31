use std::io::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    check_dir_sync_result, read_regular_file_bytes, read_regular_file_bytes_if_exists, read_regular_file_utf8, resolve_parent_dir, sync_dir,
    write_atomic, write_atomic_with_hook,
};
use crate::PlatformError;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("curvebook-platform-fs-{label}-{}-{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn list_dir_entries(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

#[test]
fn write_atomic_happy_path_creates_and_replaces_without_leftover_temps() {
    let dir = temp_dir("happy");
    let target = dir.join("project.curvebook");

    write_atomic(&target, b"first payload").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"first payload");
    assert_eq!(list_dir_entries(&dir), vec![String::from("project.curvebook")]);

    write_atomic(&target, b"second longer payload").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"second longer payload");
    assert_eq!(list_dir_entries(&dir), vec![String::from("project.curvebook")]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn write_atomic_with_hook_failure_cleans_temp_and_preserves_target() {
    let dir = temp_dir("hook-fail");
    let target = dir.join("missing.txt");

    let err = write_atomic_with_hook(&target, b"partial", |tmp| {
        assert!(tmp.exists());
        Err(Error::other("simulated crash before rename"))
    })
    .unwrap_err();
    assert!(matches!(err, PlatformError::Io { .. }));
    assert!(!target.exists());
    assert!(list_dir_entries(&dir).is_empty(), "temp files leaked: {:?}", list_dir_entries(&dir));

    write_atomic(&target, b"original intact").unwrap();
    let err2 = write_atomic_with_hook(&target, b"replacement", |_| Err(Error::other("abort"))).unwrap_err();
    assert!(matches!(err2, PlatformError::Io { .. }));
    assert_eq!(std::fs::read(&target).unwrap(), b"original intact");
    assert_eq!(list_dir_entries(&dir), vec![String::from("missing.txt")]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_parent_normalizes_to_dot_and_invalid_paths_reject() {
    assert_eq!(resolve_parent_dir(Path::new("relative.txt")), Path::new("."));
    assert!(matches!(write_atomic(Path::new(""), b"x"), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(write_atomic(Path::new("/"), b"x"), Err(PlatformError::InvalidPath { .. })));
}

#[test]
fn read_regular_file_enforces_bounds_type_and_non_blocking_checks() {
    let dir = temp_dir("bounded-read");
    let file_path = dir.join("small.txt");
    std::fs::write(&file_path, b"hello").unwrap();

    assert_eq!(read_regular_file_bytes(&file_path, 5).unwrap(), b"hello");
    assert_eq!(read_regular_file_utf8(&file_path, 5).unwrap(), "hello");
    assert!(matches!(read_regular_file_bytes(&file_path, 4), Err(PlatformError::FileTooLarge { actual_bytes: Some(5), limit_bytes: 4, .. })));

    let sparse_path = dir.join("sparse.bin");
    let sparse = std::fs::File::create(&sparse_path).unwrap();
    sparse.set_len(64 * 1024 * 1024 + 1).unwrap();
    assert!(matches!(
        read_regular_file_bytes(&sparse_path, 1024),
        Err(PlatformError::FileTooLarge { actual_bytes: Some(67_108_865), limit_bytes: 1024, .. })
    ));

    let missing_path = dir.join("missing.txt");
    assert_eq!(read_regular_file_bytes_if_exists(&missing_path, 128).unwrap(), None);
    assert!(matches!(read_regular_file_bytes(&missing_path, 128), Err(PlatformError::Io { .. })));
    assert!(matches!(read_regular_file_bytes(Path::new(""), 128), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(read_regular_file_bytes(&dir, 128), Err(PlatformError::InvalidPath { .. })));

    let invalid_utf8 = dir.join("invalid.bin");
    std::fs::write(&invalid_utf8, [0xff, 0xfe, 0x00]).unwrap();
    assert!(matches!(read_regular_file_utf8(&invalid_utf8, 16), Err(PlatformError::Io { .. })));

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn read_regular_file_rejects_fifo_symlink_to_fifo_and_char_device_without_blocking() {
    use std::time::{Duration, Instant};

    let dir = temp_dir("unix-special");
    let fifo = dir.join("input.pipe");
    let mkfifo_status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(mkfifo_status.success());

    let start = Instant::now();
    assert!(matches!(read_regular_file_bytes(&fifo, 1024), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(read_regular_file_bytes_if_exists(&fifo, 1024), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(super::open_regular_file_readonly(&fifo), Err(PlatformError::InvalidPath { .. })));

    // GAP-04-04: directly exercise the O_NONBLOCK open + fstat path on the raw FIFO without
    // pre-open `metadata()`, proving a TOCTOU swap to a FIFO returns `InvalidPath` immediately
    // instead of hanging in blocking `open(2)`.
    assert!(super::unix_o_nonblock().is_some());
    assert!(matches!(super::open_nonblocking_regular_file(&fifo, 1024, false), Err(PlatformError::InvalidPath { .. })));
    assert!(start.elapsed() < Duration::from_secs(2), "FIFO check blocked unexpectedly: {:?}", start.elapsed());

    let fifo_link = dir.join("link_to_fifo.csv");
    std::os::unix::fs::symlink(&fifo, &fifo_link).unwrap();
    assert!(matches!(read_regular_file_bytes(&fifo_link, 1024), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(super::open_regular_file_readonly(&fifo_link), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(super::open_nonblocking_regular_file(&fifo_link, 1024, false), Err(PlatformError::InvalidPath { .. })));

    let dev_zero = Path::new("/dev/zero");
    if dev_zero.exists() {
        assert!(matches!(read_regular_file_bytes(dev_zero, 1024), Err(PlatformError::InvalidPath { .. })));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn write_atomic_preserves_restrictive_permissions_and_follows_symlinks() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let dir = temp_dir("perms-symlink");
    let secret = dir.join("secret.curvebook");
    std::fs::write(&secret, b"v1").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();

    write_atomic(&secret, b"v2").unwrap();
    let mode_after = std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode_after, 0o600, "restrictive mode must be preserved across atomic overwrite");
    assert_eq!(std::fs::read(&secret).unwrap(), b"v2");

    // Update through a multi-hop symlink chain: link_outer -> link_inner -> target_dir/prefs.json
    let target_dir = dir.join("real");
    std::fs::create_dir_all(&target_dir).unwrap();
    let real_prefs = target_dir.join("prefs.json");
    std::fs::write(&real_prefs, b"{\"theme\":\"light\"}").unwrap();
    std::fs::set_permissions(&real_prefs, std::fs::Permissions::from_mode(0o640)).unwrap();

    let link_inner = dir.join("inner_prefs.json");
    symlink("real/prefs.json", &link_inner).unwrap();
    let link_outer = dir.join("outer_prefs.json");
    symlink(&link_inner, &link_outer).unwrap();

    write_atomic(&link_outer, b"{\"theme\":\"dark\"}").unwrap();
    assert!(std::fs::symlink_metadata(&link_outer).unwrap().file_type().is_symlink(), "outer symlink should remain a symlink");
    assert!(std::fs::symlink_metadata(&link_inner).unwrap().file_type().is_symlink(), "inner symlink should remain a symlink");
    assert_eq!(std::fs::read(&real_prefs).unwrap(), b"{\"theme\":\"dark\"}");
    assert_eq!(std::fs::metadata(&real_prefs).unwrap().permissions().mode() & 0o777, 0o640);
    assert!(list_dir_entries(&target_dir).iter().all(|name| !name.starts_with('.')));

    // Dangling symlink populates target without clobbering the symlink itself.
    let dangling_target = target_dir.join("future.json");
    let dangling_link = dir.join("dangling.json");
    symlink(&dangling_target, &dangling_link).unwrap();
    write_atomic(&dangling_link, b"created-via-symlink").unwrap();
    assert!(std::fs::symlink_metadata(&dangling_link).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&dangling_target).unwrap(), b"created-via-symlink");
    assert_eq!(std::fs::read(&dangling_link).unwrap(), b"created-via-symlink");

    // Writing over an existing directory is rejected explicitly.
    assert!(matches!(write_atomic(&target_dir, b"nope"), Err(PlatformError::InvalidPath { .. })));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sync_dir_ignores_unsupported_dir_fsync_but_propagates_storage_failures() {
    use std::io::ErrorKind;

    let dir = temp_dir("sync-dir");
    sync_dir(&dir).expect("sync_dir on valid directory");

    for kind in [ErrorKind::InvalidInput, ErrorKind::Unsupported, ErrorKind::PermissionDenied, ErrorKind::IsADirectory] {
        check_dir_sync_result(&dir, Err(Error::new(kind, "dir sync rejected by filesystem"))).expect("non-fatal dir sync rejection");
    }
    #[cfg(unix)]
    check_dir_sync_result(&dir, Err(Error::from_raw_os_error(9))).expect("EBADF on read-only dir fd is ignored");

    let storage_full = check_dir_sync_result(&dir, Err(Error::new(ErrorKind::StorageFull, "no space left"))).unwrap_err();
    assert!(matches!(storage_full, PlatformError::Io { .. }));

    #[cfg(unix)]
    {
        let eio = check_dir_sync_result(&dir, Err(Error::from_raw_os_error(5))).unwrap_err();
        assert!(matches!(eio, PlatformError::Io { .. }));
    }

    let missing = sync_dir(&dir.join("does-not-exist")).unwrap_err();
    assert!(matches!(missing, PlatformError::Io { .. }));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn write_staged_sibling_cleans_up_on_drop_and_supports_explicit_handoff() {
    use super::write_staged_sibling;

    let dir = temp_dir("staged-sibling");
    let target = dir.join("weird name!?.json");

    // Dropping without handoff removes the staged file.
    let dropped_path = {
        let staged = write_staged_sibling(&dir, &target, "stage", b"ephemeral", None).unwrap();
        let p = staged.path().to_path_buf();
        assert!(p.is_file());
        assert_eq!(std::fs::read(&p).unwrap(), b"ephemeral");
        let fname = p.file_name().unwrap().to_string_lossy();
        assert!(fname.starts_with(".weirdname.json.stage."), "unexpected staged name: {fname}");
        p
    };
    assert!(!dropped_path.exists(), "dropped StagedSibling must remove file");

    // Explicit handoff via `into_path` preserves the file for caller-managed commit/cleanup.
    let staged = write_staged_sibling(&dir, &target, "stage", b"handed-off", None).unwrap();
    let handed_off = staged.into_path();
    assert!(handed_off.is_file());
    assert_eq!(std::fs::read(&handed_off).unwrap(), b"handed-off");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_dir_all_if_not_symlink_removes_regular_dirs_and_rejects_symlinks_and_files() {
    use super::remove_dir_all_if_not_symlink;

    let dir = temp_dir("remove-dir");
    let regular_sub = dir.join("nested/child");
    std::fs::create_dir_all(&regular_sub).unwrap();
    std::fs::write(regular_sub.join("data.txt"), b"ok").unwrap();

    let regular_file = dir.join("file.txt");
    std::fs::write(&regular_file, b"not a dir").unwrap();
    assert!(matches!(remove_dir_all_if_not_symlink(&regular_file), Err(PlatformError::InvalidPath { .. })));

    #[cfg(unix)]
    {
        let target_dir = dir.join("kept-target");
        std::fs::create_dir_all(&target_dir).unwrap();
        std::fs::write(target_dir.join("keep.txt"), b"stay").unwrap();
        let symlink_dir = dir.join("link-dir");
        std::os::unix::fs::symlink(&target_dir, &symlink_dir).unwrap();
        assert!(matches!(remove_dir_all_if_not_symlink(&symlink_dir), Err(PlatformError::InvalidPath { .. })));
        assert!(target_dir.join("keep.txt").is_file(), "symlink target must not be deleted");
    }

    remove_dir_all_if_not_symlink(&dir.join("nested")).unwrap();
    assert!(!dir.join("nested").exists());
    remove_dir_all_if_not_symlink(&dir).unwrap();
    assert!(!dir.exists());
}

#[test]
fn gap_04_07_sweep_stale_temp_files_cleans_dead_orphans_without_touching_live_writers() {
    use std::time::Duration;

    use super::{parse_sibling_temp_name, sweep_stale_temp_files, sweep_stale_temp_files_inner};

    assert_eq!(parse_sibling_temp_name(".my.proj.curvebook.tmp.4242.7"), Some(("my.proj.curvebook", "tmp", 4242, 7)));
    assert_eq!(parse_sibling_temp_name(".gitignore"), None);
    assert_eq!(parse_sibling_temp_name("not_hidden.tmp.4242.7"), None);
    assert_eq!(parse_sibling_temp_name(".file.tmp.0.1"), None);

    let dir = temp_dir("stale-sweep");
    let cur_pid = std::process::id();

    // Obtain a guaranteed-dead PID by spawning and reaping a trivial child.
    #[cfg(unix)]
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
    #[cfg(not(unix))]
    let dead_pid = cur_pid.wrapping_add(50_000).max(2);

    let stale_orphan = dir.join(format!(".project.curvebook.tmp.{dead_pid}.1"));
    let other_stem_orphan = dir.join(format!(".other.curvebook.tmp.{dead_pid}.2"));
    let stage_orphan = dir.join(format!(".project.curvebook.stage.{dead_pid}.3"));
    let cbbak_orphan = dir.join(format!(".export.png.cbbak.{dead_pid}.4"));
    let cbexp_orphan = dir.join(format!(".export.png.cbexp.{dead_pid}.5"));
    let export_bak_orphan = dir.join(format!(".cb-export-bak.{dead_pid}.6.tmp"));
    let evict_tmp_orphan = dir.join(format!(".curvebook.lock.evict.tmp.{dead_pid}.7"));
    let evict_reclaim_orphan = dir.join(format!(".curvebook.lock.evict.reclaim.tmp.{dead_pid}.8"));
    let live_self = dir.join(format!(".project.curvebook.tmp.{cur_pid}.99"));
    let unrelated_hidden = dir.join(".gitignore");
    let unknown_tag = dir.join(format!(".project.curvebook.keep.{dead_pid}.9"));
    for f in [
        &stale_orphan,
        &other_stem_orphan,
        &stage_orphan,
        &cbbak_orphan,
        &cbexp_orphan,
        &export_bak_orphan,
        &evict_tmp_orphan,
        &evict_reclaim_orphan,
        &live_self,
        &unrelated_hidden,
        &unknown_tag,
    ] {
        std::fs::write(f, b"data").unwrap();
    }

    assert_eq!(parse_sibling_temp_name(&format!(".curvebook.lock.evict.tmp.{dead_pid}.7")), Some(("curvebook.lock.evict", "tmp", dead_pid, 7)));
    assert_eq!(
        parse_sibling_temp_name(&format!(".curvebook.lock.evict.reclaim.tmp.{dead_pid}.8")),
        Some(("curvebook.lock.evict.reclaim", "tmp", dead_pid, 8))
    );

    #[cfg(unix)]
    let symlink_orphan = {
        let real_keep = dir.join("keep.txt");
        std::fs::write(&real_keep, b"do not delete").unwrap();
        let link = dir.join(format!(".project.curvebook.tmp.{dead_pid}.14"));
        std::os::unix::fs::symlink(&real_keep, &link).unwrap();
        link
    };

    // High max_age must preserve newly created files even for dead PIDs.
    assert_eq!(sweep_stale_temp_files(&dir, Duration::from_secs(3600)).unwrap(), 0);
    assert!(stale_orphan.exists());

    // Stem-filtered sweep removes matching stem's known dead-PID sibling temps (`.tmp.` and `.stage.`)
    // on Unix where foreign PID liveness can be determined; on non-Unix unknown foreign PIDs are
    // conservatively preserved until `STALE_TEMP_HARD_MAX_AGE` (CB-255).
    #[cfg(unix)]
    {
        assert_eq!(sweep_stale_temp_files_inner(&dir, Some("project.curvebook"), Duration::ZERO, 1024).unwrap(), 2);
        assert!(!stale_orphan.exists(), "matching dead-PID .tmp. orphan must be removed");
        assert!(!stage_orphan.exists(), "matching dead-PID .stage. orphan must be removed");
        assert!(other_stem_orphan.exists(), "non-matching stem must be preserved by stem-filtered sweep");
        assert!(live_self.exists(), "active current-PID temp file must never be removed");
        assert!(unrelated_hidden.exists());
        assert!(unknown_tag.exists(), "unknown tag must never be swept");
        assert!(std::fs::symlink_metadata(&symlink_orphan).unwrap().file_type().is_symlink());

        // Full directory sweep cleans all remaining known CurveBook temp tags and patterns.
        assert_eq!(sweep_stale_temp_files(&dir, Duration::ZERO).unwrap(), 6);
        for gone in [&other_stem_orphan, &cbbak_orphan, &cbexp_orphan, &export_bak_orphan, &evict_tmp_orphan, &evict_reclaim_orphan] {
            assert!(!gone.exists(), "expected stale orphan `{}` to be swept", gone.display());
        }
        assert!(live_self.exists());
        assert!(unrelated_hidden.exists());
        assert!(unknown_tag.exists());
    }
    #[cfg(not(unix))]
    {
        assert_eq!(sweep_stale_temp_files_inner(&dir, Some("project.curvebook"), Duration::ZERO, 1024).unwrap(), 0);
        assert_eq!(sweep_stale_temp_files(&dir, Duration::ZERO).unwrap(), 0);
        assert!(stale_orphan.exists(), "unknown-PID orphan must be preserved on non-Unix");
        assert!(other_stem_orphan.exists(), "unknown-PID orphan must be preserved on non-Unix");

        // Confirmed-dead cleanup still works across platforms via the injected liveness seam.
        assert_eq!(
            super::sweep_stale_temp_files_with(&dir, Some("project.curvebook"), Duration::ZERO, 1024, &|pid| Some(pid != dead_pid)).unwrap(),
            2
        );
        assert!(!stale_orphan.exists());
        assert!(!stage_orphan.exists());
        assert!(other_stem_orphan.exists());
        assert_eq!(super::sweep_stale_temp_files_with(&dir, None, Duration::ZERO, 1024, &|pid| Some(pid != dead_pid)).unwrap(), 6);
        for gone in [&other_stem_orphan, &cbbak_orphan, &cbexp_orphan, &export_bak_orphan, &evict_tmp_orphan, &evict_reclaim_orphan] {
            assert!(!gone.exists(), "expected stale orphan `{}` to be swept", gone.display());
        }
        assert!(live_self.exists());
        assert!(unrelated_hidden.exists());
        assert!(unknown_tag.exists());
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn simultaneous_guarded_writes_serialize_and_reject_losing_writer() {
    use std::sync::{Arc, Barrier};

    use super::{AtomicWriteGuard, FileFingerprint, write_atomic_guarded_with_hook};

    let dir = temp_dir("simultaneous-guarded");
    let target = dir.join("shared.curvebook");
    write_atomic(&target, b"initial-state").unwrap();
    let expected = FileFingerprint::capture(&target).unwrap().expect("initial fingerprint");

    let barrier = Arc::new(Barrier::new(2));
    let t1_path = target.clone();
    let t1_fp = expected.clone();
    let t1_barrier = Arc::clone(&barrier);
    let h1 = std::thread::spawn(move || {
        let guard = AtomicWriteGuard::default().with_expected_fingerprint(Some(t1_fp));
        write_atomic_guarded_with_hook(&t1_path, b"writer-one-payload", &guard, |_| {
            t1_barrier.wait();
            Ok(())
        })
    });

    let t2_path = target.clone();
    let t2_fp = expected;
    let t2_barrier = Arc::clone(&barrier);
    let h2 = std::thread::spawn(move || {
        let guard = AtomicWriteGuard::default().with_expected_fingerprint(Some(t2_fp));
        write_atomic_guarded_with_hook(&t2_path, b"writer-two-payload", &guard, |_| {
            t2_barrier.wait();
            Ok(())
        })
    });

    let r1 = h1.join().unwrap();
    let r2 = h2.join().unwrap();
    let (ok_bytes, err) = match (r1, r2) {
        (Ok(_), Err(e)) => (b"writer-one-payload".as_slice(), e),
        (Err(e), Ok(_)) => (b"writer-two-payload".as_slice(), e),
        (other1, other2) => panic!("expected exactly one winner and one conflict, got ({other1:?}, {other2:?})"),
    };
    assert!(matches!(err, PlatformError::ModifiedExternally { .. }), "losing writer must receive ModifiedExternally, got {err:?}");
    assert_eq!(std::fs::read(&target).unwrap(), ok_bytes);
    assert_eq!(list_dir_entries(&dir), vec![String::from("shared.curvebook")]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn guarded_write_fast_fails_on_length_mismatch_before_staging_and_catches_same_length_conflict() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{AtomicWriteGuard, FileFingerprint, write_atomic_guarded_with_hook};

    let dir = temp_dir("guarded-fast-fail");
    let target = dir.join("doc.curvebook");
    write_atomic(&target, b"aaaa").unwrap();
    let fp_v1 = FileFingerprint::capture(&target).unwrap().expect("v1 fingerprint");

    // 1. Different-length external modification must fast-fail before staging / before_rename.
    write_atomic(&target, b"aaaa-longer").unwrap();
    let hook_called = AtomicBool::new(false);
    let err =
        write_atomic_guarded_with_hook(&target, b"new-payload", &AtomicWriteGuard::default().with_expected_fingerprint(Some(fp_v1.clone())), |_| {
            hook_called.store(true, Ordering::SeqCst);
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(err, PlatformError::ModifiedExternally { .. }), "expected ModifiedExternally, got {err:?}");
    assert!(!hook_called.load(Ordering::SeqCst), "length-mismatch fast-fail must abort before staging/before_rename");

    // 2. Same-length external modification is still caught by the authoritative hash under the lock.
    write_atomic(&target, b"bbbb").unwrap();
    let err2 =
        write_atomic_guarded_with_hook(&target, b"new-payload", &AtomicWriteGuard::default().with_expected_fingerprint(Some(fp_v1)), |_| Ok(()))
            .unwrap_err();
    assert!(matches!(err2, PlatformError::ModifiedExternally { .. }), "expected ModifiedExternally on same-length edit, got {err2:?}");
    assert_eq!(std::fs::read(&target).unwrap(), b"bbbb");
    assert_eq!(list_dir_entries(&dir), vec![String::from("doc.curvebook")]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "macos")]
#[test]
fn write_atomic_preserves_macos_xattrs_and_finder_tags() {
    let dir = temp_dir("macos-xattr");
    let target = dir.join("tagged.curvebook");
    std::fs::write(&target, b"v1").unwrap();

    let status1 = std::process::Command::new("/usr/bin/xattr").args(["-w", "user.note", "important-run", target.to_str().unwrap()]).status().unwrap();
    assert!(status1.success());
    let tag_hex = "62706c6973743030a10153526564080a000000000000010100000000000000020000000000000000000000000000000e";
    let status2 = std::process::Command::new("/usr/bin/xattr")
        .args(["-wx", "com.apple.metadata:_kMDItemUserTags", tag_hex, target.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(status2.success());
    let status3 = std::process::Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", "0081;00000000;Test;", target.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(status3.success());

    use super::{AtomicWriteGuard, write_atomic_guarded};
    let guard = AtomicWriteGuard::default().with_preserve_os_metadata(true);
    let _ = write_atomic_guarded(&target, b"v2", &guard).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"v2");

    let note_out = std::process::Command::new("/usr/bin/xattr").args(["-p", "user.note", target.to_str().unwrap()]).output().unwrap();
    assert!(note_out.status.success());
    assert_eq!(String::from_utf8_lossy(&note_out.stdout).trim(), "important-run");

    let tag_out =
        std::process::Command::new("/usr/bin/xattr").args(["-px", "com.apple.metadata:_kMDItemUserTags", target.to_str().unwrap()]).output().unwrap();
    assert!(tag_out.status.success());
    let got_hex: String = String::from_utf8_lossy(&tag_out.stdout).chars().filter(char::is_ascii_hexdigit).collect();
    assert_eq!(got_hex.to_ascii_lowercase(), tag_hex);

    let quar_out = std::process::Command::new("/usr/bin/xattr").args(["-p", "com.apple.quarantine", target.to_str().unwrap()]).output().unwrap();
    assert!(!quar_out.status.success(), "quarantine xattr must not be copied");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn audit_sweep_deletes_only_when_pid_proven_dead_and_hard_age_overrides() {
    use std::time::Duration;

    use super::{STALE_TEMP_HARD_MAX_AGE, sweep_stale_temp_files_with};

    let dir = temp_dir("stale-sweep-seam");
    let other_pid = std::process::id().wrapping_add(7).max(2);
    for (verdict, expect_removed) in [(None, 0usize), (Some(true), 0), (Some(false), 1)] {
        let f = dir.join(format!(".p.curvebook.tmp.{other_pid}.1"));
        std::fs::write(&f, b"x").unwrap();
        let n = sweep_stale_temp_files_with(&dir, None, Duration::ZERO, 1024, &|_| verdict).unwrap();
        assert_eq!(n, expect_removed, "verdict {verdict:?}");
        assert_eq!(f.exists(), expect_removed == 0, "verdict {verdict:?}");
        let _ = std::fs::remove_file(&f);
    }

    // Hard age limit removes even a "live" (reused) PID, but not a merely old-by-max_age file.
    let f = dir.join(format!(".p.curvebook.tmp.{other_pid}.2"));
    std::fs::write(&f, b"x").unwrap();
    let ancient = std::time::SystemTime::now() - STALE_TEMP_HARD_MAX_AGE - Duration::from_secs(60);
    std::fs::OpenOptions::new().write(true).open(&f).unwrap().set_modified(ancient).unwrap();
    assert_eq!(sweep_stale_temp_files_with(&dir, None, Duration::ZERO, 1024, &|_| Some(true)).unwrap(), 1);
    assert!(!f.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn auto_sweep_cooldown_throttles_repeat_scans_per_directory() {
    use std::time::{Duration, Instant};

    use super::{AUTO_SWEEP_COOLDOWN, sanitize_temp_tag, should_run_auto_sweep_at};

    assert_eq!(sanitize_temp_tag("cbexp"), "cbexp");
    assert_eq!(sanitize_temp_tag("!!!"), "tmp");
    assert_eq!(sanitize_temp_tag("a_b-c12345678901234567890"), "a_b-c12345678901");

    let dir_a = temp_dir("auto-sweep-a");
    let dir_b = temp_dir("auto-sweep-b");
    let t0 = Instant::now();

    assert!(should_run_auto_sweep_at(&dir_a, t0));
    assert!(!should_run_auto_sweep_at(&dir_a, t0 + Duration::from_secs(1)));
    assert!(!should_run_auto_sweep_at(&dir_a, t0 + AUTO_SWEEP_COOLDOWN - Duration::from_millis(1)));
    // Distinct directory is tracked independently.
    assert!(should_run_auto_sweep_at(&dir_b, t0 + Duration::from_secs(1)));
    // Once cooldown elapses, the directory becomes eligible again.
    assert!(should_run_auto_sweep_at(&dir_a, t0 + AUTO_SWEEP_COOLDOWN));

    let _ = std::fs::remove_dir_all(&dir_a);
    let _ = std::fs::remove_dir_all(&dir_b);
}

#[cfg(unix)]
#[test]
fn target_write_lock_key_matches_before_and_after_creation_across_symlinked_ancestor() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir("lock-key-symlink");
    let real_sub = dir.join("real");
    std::fs::create_dir_all(&real_sub).unwrap();
    let alias_sub = dir.join("alias");
    symlink(&real_sub, &alias_sub).unwrap();

    let alias_target = alias_sub.join("brand_new.curvebook");
    let real_target = real_sub.join("brand_new.curvebook");
    let key_alias_pre = super::target_write_lock_key(&alias_target);
    let key_real_pre = super::target_write_lock_key(&real_target);
    assert_eq!(key_alias_pre, key_real_pre, "pre-creation lock keys must match across symlinked ancestor");

    let alias_deep = alias_sub.join("missing_a").join("missing_b").join("deep.curvebook");
    let real_deep = real_sub.join("missing_a").join("missing_b").join("deep.curvebook");
    assert_eq!(super::target_write_lock_key(&alias_deep), super::target_write_lock_key(&real_deep));

    write_atomic(&alias_target, b"created").unwrap();
    let key_alias_post = super::target_write_lock_key(&alias_target);
    let key_real_post = super::target_write_lock_key(&real_target);
    assert_eq!(key_alias_pre, key_alias_post, "pre- and post-creation keys must match");
    assert_eq!(key_alias_post, key_real_post);

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn write_lock_dir_and_file_refuse_symlinks_permissive_modes_and_honor_timeout() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
    use std::time::{Duration, Instant};

    assert!(super::unix_o_nofollow().is_some());

    let root = temp_dir("lock-hardening");
    let xdg_ok = root.join("xdg_ok");
    std::fs::create_dir(&xdg_ok).unwrap();
    std::fs::set_permissions(&xdg_ok, std::fs::Permissions::from_mode(0o700)).unwrap();
    let tmp_fallback = root.join("tmp_fallback");
    std::fs::create_dir(&tmp_fallback).unwrap();

    // 1. Verified XDG_RUNTIME_DIR -> `<xdg>/curvebook/write-locks` (0o700).
    let xdg_lock_dir =
        super::resolve_unix_write_lock_dir_with_env(&|k| (k == "XDG_RUNTIME_DIR").then(|| xdg_ok.as_os_str().to_os_string()), &tmp_fallback).unwrap();
    assert_eq!(xdg_lock_dir, xdg_ok.join("curvebook").join("write-locks"));
    assert_eq!(std::fs::symlink_metadata(&xdg_lock_dir).unwrap().mode() & 0o777, 0o700);

    // 2. Permissive or symlink XDG_RUNTIME_DIR falls back to `<tmp>/curvebook-uid-<uid>/write-locks` (0o700).
    let xdg_open = root.join("xdg_open");
    std::fs::create_dir(&xdg_open).unwrap();
    std::fs::set_permissions(&xdg_open, std::fs::Permissions::from_mode(0o755)).unwrap();
    let uid = crate::private_fs::current_unix_uid().unwrap();
    let fallback_lock_dir =
        super::resolve_unix_write_lock_dir_with_env(&|k| (k == "XDG_RUNTIME_DIR").then(|| xdg_open.as_os_str().to_os_string()), &tmp_fallback)
            .unwrap();
    assert_eq!(fallback_lock_dir, tmp_fallback.join(format!("curvebook-uid-{uid}")).join("write-locks"));
    assert_eq!(std::fs::symlink_metadata(&fallback_lock_dir).unwrap().mode() & 0o777, 0o700);

    // 3. Compromised fallback root (symlink or permissive) fails closed.
    let poisoned_tmp = root.join("poisoned_tmp");
    std::fs::create_dir(&poisoned_tmp).unwrap();
    let victim = root.join("victim");
    std::fs::create_dir(&victim).unwrap();
    symlink(&victim, poisoned_tmp.join(format!("curvebook-uid-{uid}"))).unwrap();
    assert!(matches!(super::resolve_unix_write_lock_dir_with_env(&|_| None, &poisoned_tmp), Err(PlatformError::InvalidPath { .. })));

    // 4. Lockfile open enforces 0o600 and refuses symlink, directory, and permissive lockfiles/dirs.
    let lock_file = super::open_verified_lock_file_in(&xdg_lock_dir, "valid.lock").unwrap();
    assert_eq!(lock_file.metadata().unwrap().mode() & 0o777, 0o600);

    let outside_victim = root.join("outside.txt");
    std::fs::write(&outside_victim, b"untouched").unwrap();
    symlink(&outside_victim, xdg_lock_dir.join("sym.lock")).unwrap();
    assert!(matches!(super::open_verified_lock_file_in(&xdg_lock_dir, "sym.lock"), Err(PlatformError::InvalidPath { .. })));

    std::fs::create_dir(xdg_lock_dir.join("dir.lock")).unwrap();
    assert!(matches!(super::open_verified_lock_file_in(&xdg_lock_dir, "dir.lock"), Err(PlatformError::InvalidPath { .. })));

    let perm_lock = xdg_lock_dir.join("perm.lock");
    std::fs::write(&perm_lock, b"").unwrap();
    std::fs::set_permissions(&perm_lock, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(super::open_verified_lock_file_in(&xdg_lock_dir, "perm.lock"), Err(PlatformError::InvalidPath { .. })));

    let open_dir = root.join("open_lock_dir");
    std::fs::create_dir(&open_dir).unwrap();
    std::fs::set_permissions(&open_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(super::open_verified_lock_file_in(&open_dir, "x.lock"), Err(PlatformError::InvalidPath { .. })));

    // 5. Bounded OS flock polling times out promptly while another descriptor holds the lock.
    let lock_path = xdg_lock_dir.join("valid.lock");
    let second_fd = super::open_verified_lock_file_in(&xdg_lock_dir, "valid.lock").unwrap();
    assert!(super::acquire_os_flock_with_timeout(&lock_file, &lock_path, Duration::from_secs(1)).unwrap());
    let start = Instant::now();
    let timeout_err = super::acquire_os_flock_with_timeout(&second_fd, &lock_path, Duration::from_millis(40)).unwrap_err();
    assert!(matches!(timeout_err, PlatformError::Io { .. }));
    assert!(start.elapsed() < Duration::from_secs(2), "OS lock timeout must be bounded");
    lock_file.unlock().unwrap();
    drop(lock_file);
    assert!(super::acquire_os_flock_with_timeout(&second_fd, &lock_path, Duration::from_secs(1)).unwrap());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn read_regular_file_bytes_with_fingerprint_matches_capture_and_handles_missing() {
    let dir = temp_dir("read-with-fp");
    let file = dir.join("payload.bin");
    let missing = dir.join("missing.bin");
    let payload = b"single-pass-fingerprint-payload";
    write_atomic(&file, payload).unwrap();

    let (bytes, fp) = super::read_regular_file_bytes_with_fingerprint(&file, 1024).unwrap();
    assert_eq!(bytes, payload);
    assert_eq!(Some(fp.clone()), super::FileFingerprint::capture(&file).unwrap());
    assert_eq!(super::read_regular_file_bytes_with_fingerprint_if_exists(&file, 1024).unwrap(), Some((payload.to_vec(), fp)));
    assert_eq!(super::read_regular_file_bytes_with_fingerprint_if_exists(&missing, 1024).unwrap(), None);
    assert!(matches!(super::read_regular_file_bytes_with_fingerprint(&file, payload.len() - 1), Err(PlatformError::FileTooLarge { .. })));

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn paths_refer_to_same_file_canonicalizes_parent_for_nonexistent_leaves() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir("same-file-parent-canon");
    let real_sub = dir.join("real");
    std::fs::create_dir(&real_sub).unwrap();
    let link_sub = dir.join("alias");
    symlink(&real_sub, &link_sub).unwrap();

    let missing_via_real = real_sub.join("future.csv");
    let missing_via_link = link_sub.join("future.csv");
    let other_via_link = link_sub.join("other.csv");

    assert!(super::paths_refer_to_same_file(&missing_via_real, &missing_via_link));
    assert!(!super::paths_refer_to_same_file(&missing_via_real, &other_via_link));

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn canonical_path_of_missing_leaf_resolves_symlinked_parents_and_rejects_present_or_dangling_leaves() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir("missing-leaf-canon");
    let real_sub = dir.join("real");
    std::fs::create_dir(&real_sub).unwrap();
    let link_sub = dir.join("alias");
    symlink(&real_sub, &link_sub).unwrap();
    let canon_real = std::fs::canonicalize(&real_sub).unwrap();

    // A missing leaf under a symlinked parent gets the canonical parent's spelling.
    assert_eq!(super::canonical_path_of_missing_leaf(&link_sub.join("gone.csv")), Some(canon_real.join("gone.csv")));
    assert_eq!(super::canonical_path_of_missing_leaf(&real_sub.join("gone.csv")), Some(canon_real.join("gone.csv")));

    // An existing leaf is not "missing".
    std::fs::write(real_sub.join("here.csv"), b"1\n").unwrap();
    assert_eq!(super::canonical_path_of_missing_leaf(&link_sub.join("here.csv")), None);

    // A dangling symlink is present as an entry, with or without a trailing `/` or `/.`.
    symlink(dir.join("nowhere.csv"), real_sub.join("dangling.csv")).unwrap();
    for spelled in ["dangling.csv", "dangling.csv/", "dangling.csv/."] {
        assert_eq!(super::canonical_path_of_missing_leaf(&link_sub.join(spelled)), None, "{spelled}");
    }

    // A missing parent cannot be canonicalized; a path without a file name has no leaf.
    assert_eq!(super::canonical_path_of_missing_leaf(&dir.join("absent-dir").join("x.csv")), None);
    assert_eq!(super::canonical_path_of_missing_leaf(Path::new("/")), None);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn windows_write_lock_dir_is_isolated_per_sid() {
    let base = Path::new("/tmp/test-temp");
    let a = super::locks::windows_write_lock_dir_for_sid(base, "S-1-5-21-100-1001");
    let b = super::locks::windows_write_lock_dir_for_sid(base, "S-1-5-21-100-1002");
    assert_ne!(a, b);
    assert_eq!(a, base.join("curvebook-sid-S-1-5-21-100-1001").join("write-locks"));
}

#[test]
fn exported_pid_and_unix_flags_work() {
    assert_eq!(super::is_pid_alive(std::process::id()), Some(true));
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, symlink};
        let dir = temp_dir("o-nofollow-check");
        let real = dir.join("real.txt");
        let link = dir.join("link.txt");
        std::fs::write(&real, b"ok").unwrap();
        symlink(&real, &link).unwrap();
        let nofollow = super::unix_o_nofollow().expect("supported unix target must define O_NOFOLLOW");
        let err = std::fs::OpenOptions::new().read(true).custom_flags(nofollow).open(&link).unwrap_err();
        assert!(super::is_unix_eloop(&err), "expected ELOOP from O_NOFOLLOW, got {err:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn read_regular_file_bytes_no_symlink_if_exists_handles_missing_regular_oversized_and_symlink() {
    let dir = temp_dir("read-no-symlink");
    let missing = dir.join("missing.json");
    assert_eq!(super::read_regular_file_bytes_no_symlink_if_exists(&missing, 1024).unwrap(), None);

    let real = dir.join("real.json");
    std::fs::write(&real, b"hello world").unwrap();
    assert_eq!(super::read_regular_file_bytes_no_symlink_if_exists(&real, 1024).unwrap().as_deref(), Some(&b"hello world"[..]));
    assert!(matches!(super::read_regular_file_bytes_no_symlink_if_exists(&real, 4), Err(PlatformError::FileTooLarge { .. })));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = dir.join("link.json");
        symlink(&real, &link).unwrap();
        assert!(matches!(super::read_regular_file_bytes_no_symlink_if_exists(&link, 1024), Err(PlatformError::PathEscape { .. })));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_regular_file_bounded_no_follow_rejects_symlinks_non_regular_and_oversized() {
    let dir = temp_dir("open-bounded-no-follow");
    let real = dir.join("archive.curvebook");
    std::fs::write(&real, b"0123456789").unwrap();

    let (file, len) = super::open_regular_file_bounded_no_follow(&real, 1024).expect("regular file opens");
    assert_eq!(len, 10);
    drop(file);

    assert!(matches!(super::open_regular_file_bounded_no_follow(Path::new(""), 1024), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(super::open_regular_file_bounded_no_follow(&dir, 1024), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(super::open_regular_file_bounded_no_follow(&real, 4), Err(PlatformError::FileTooLarge { .. })));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = dir.join("link.curvebook");
        symlink(&real, &link).unwrap();
        assert!(matches!(super::open_regular_file_bounded_no_follow(&link, 1024), Err(PlatformError::PathEscape { .. })));

        let dangling = dir.join("dangling.curvebook");
        symlink(dir.join("missing.curvebook"), &dangling).unwrap();
        assert!(matches!(super::open_regular_file_bounded_no_follow(&dangling, 1024), Err(PlatformError::PathEscape { .. })));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn is_pid_alive_falls_through_to_kill_probe_when_proc_hides_pid() {
    let mut kill_called = false;
    // Simulate Linux `/proc` mounted with `hidepid=1`/`hidepid=2`: `/proc/<pid>` is absent,
    // while `kill -0` returns `EPERM` -> `Some(true)` for another user's live process.
    let res = super::sweep::is_pid_alive_with_probes(
        42_424,
        100,
        |_| false,
        |pid| {
            kill_called = true;
            assert_eq!(pid, 42_424);
            Some(true)
        },
    );
    assert!(kill_called, "missing /proc/<pid> must fall through to kill -0 probe");
    assert_eq!(res, Some(true));

    // Positive `/proc/<pid>` visibility short-circuits without invoking `kill`.
    let res_visible = super::sweep::is_pid_alive_with_probes(42_424, 100, |_| true, |_| panic!("kill probe should not run when /proc/<pid> exists"));
    assert_eq!(res_visible, Some(true));

    // When both `/proc` and `kill -0` report ESRCH, returns `Some(false)`.
    let res_dead = super::sweep::is_pid_alive_with_probes(42_424, 100, |_| false, |_| Some(false));
    assert_eq!(res_dead, Some(false));
}

#[test]
fn windows_non_surrogate_reparse_classification_distinguishes_placeholders_from_symlinks() {
    use crate::private_fs::{FILE_ATTRIBUTE_REPARSE_POINT, is_windows_non_surrogate_reparse_attrs};

    // Normal regular file (no reparse attribute): open with FILE_FLAG_OPEN_REPARSE_POINT.
    assert!(!is_windows_non_surrogate_reparse_attrs(0x0020, false));
    assert!(super::read::should_open_windows_reparse_point_raw(0x0020, false));

    // Cloud-file placeholder / deduplicated file (reparse point, NOT a name surrogate):
    // must NOT be opened with FILE_FLAG_OPEN_REPARSE_POINT so the filter driver hydrates data.
    assert!(is_windows_non_surrogate_reparse_attrs(FILE_ATTRIBUTE_REPARSE_POINT | 0x0020, false));
    assert!(!super::read::should_open_windows_reparse_point_raw(FILE_ATTRIBUTE_REPARSE_POINT | 0x0020, false));

    // Name-surrogate reparse point (symlink / mount point / junction): rejected by `is_symlink()`.
    assert!(!is_windows_non_surrogate_reparse_attrs(FILE_ATTRIBUTE_REPARSE_POINT, true));
    assert!(super::read::should_open_windows_reparse_point_raw(FILE_ATTRIBUTE_REPARSE_POINT, true));
}

#[test]
fn parse_write_lock_key_from_name_enforces_exact_sha256_lock_format() {
    let valid_hex = crate::sha256::sha256_hex(b"sample-target");
    let valid_name = format!("{valid_hex}.lock");
    assert_eq!(super::parse_write_lock_key_from_name(&valid_name), Some(crate::sha256::sha256_bytes(b"sample-target")));

    assert_eq!(super::parse_write_lock_key_from_name(&valid_hex.to_ascii_uppercase()), None);
    assert_eq!(super::parse_write_lock_key_from_name(&format!("{}.lock", valid_hex.to_ascii_uppercase())), None);
    assert_eq!(super::parse_write_lock_key_from_name("short.lock"), None);
    assert_eq!(super::parse_write_lock_key_from_name(&valid_hex), None);
    assert_eq!(super::parse_write_lock_key_from_name(&format!("{}.lock", "g".repeat(64))), None);

    // Windows STATUS_DELETE_PENDING retry policy: retry transient Io before final attempt only;
    // never retry InvalidPath or non-Windows errors.
    let io_err = PlatformError::Io { context: String::from("open"), message: String::from("access denied") };
    let invalid_err = PlatformError::InvalidPath { reason: String::from("symlink") };
    assert!(super::should_retry_lock_open(true, &io_err, 0, 8));
    assert!(!super::should_retry_lock_open(true, &io_err, 7, 8));
    assert!(!super::should_retry_lock_open(true, &invalid_err, 0, 8));
    assert!(!super::should_retry_lock_open(false, &io_err, 0, 8));
}

#[cfg(unix)]
#[test]
fn resolve_existing_unix_write_lock_dir_rejects_symlink_or_permissive_base_root_and_skips_missing() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let root = temp_dir("existing-lock-dir");
    let uid = crate::private_fs::current_unix_uid().unwrap();

    // 1. Missing base_root returns Ok(None) without creating anything.
    let empty_tmp = root.join("empty_tmp");
    std::fs::create_dir(&empty_tmp).unwrap();
    assert_eq!(super::resolve_existing_unix_write_lock_dir_with_env(&|_| None, &empty_tmp).unwrap(), None);
    assert!(!empty_tmp.join(format!("curvebook-uid-{uid}")).exists());

    // 2. Symlinked base_root (`curvebook-uid-<uid>`) is rejected fail-closed instead of followed.
    let symlink_tmp = root.join("symlink_tmp");
    std::fs::create_dir(&symlink_tmp).unwrap();
    let victim = root.join("victim");
    std::fs::create_dir_all(victim.join("write-locks")).unwrap();
    std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(victim.join("write-locks"), std::fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&victim, symlink_tmp.join(format!("curvebook-uid-{uid}"))).unwrap();
    assert!(matches!(super::resolve_existing_unix_write_lock_dir_with_env(&|_| None, &symlink_tmp), Err(PlatformError::InvalidPath { .. })));

    // 3. Permissive (0o755) base_root is rejected fail-closed.
    let perm_tmp = root.join("perm_tmp");
    let perm_base = perm_tmp.join(format!("curvebook-uid-{uid}"));
    std::fs::create_dir_all(perm_base.join("write-locks")).unwrap();
    std::fs::set_permissions(&perm_base, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(super::resolve_existing_unix_write_lock_dir_with_env(&|_| None, &perm_tmp), Err(PlatformError::InvalidPath { .. })));

    // 4. Strict 0o700 base_root + missing `write-locks` returns Ok(None); strict 0o700 `write-locks` returns Ok(Some).
    std::fs::set_permissions(&perm_base, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::remove_dir(perm_base.join("write-locks")).unwrap();
    assert_eq!(super::resolve_existing_unix_write_lock_dir_with_env(&|_| None, &perm_tmp).unwrap(), None);
    std::fs::create_dir(perm_base.join("write-locks")).unwrap();
    std::fs::set_permissions(perm_base.join("write-locks"), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(super::resolve_existing_unix_write_lock_dir_with_env(&|_| None, &perm_tmp).unwrap(), Some(perm_base.join("write-locks")));

    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn sweep_stale_write_locks_prunes_old_unlocked_and_preserves_active_fresh_symlinks_and_others() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::time::{Duration, SystemTime};

    let root = temp_dir("sweep-write-locks");
    let lock_dir = root.join("write-locks");
    std::fs::create_dir(&lock_dir).unwrap();
    std::fs::set_permissions(&lock_dir, std::fs::Permissions::from_mode(0o700)).unwrap();

    let now = SystemTime::now();
    let old_time = now - Duration::from_secs(48 * 60 * 60);
    let fresh_time = now - Duration::from_secs(60);

    let stale_name = format!("{}.lock", crate::sha256::sha256_hex(b"stale-path"));
    let fresh_name = format!("{}.lock", crate::sha256::sha256_hex(b"fresh-path"));
    let active_name = format!("{}.lock", crate::sha256::sha256_hex(b"active-path"));
    let symlink_name = format!("{}.lock", crate::sha256::sha256_hex(b"symlink-path"));
    let unrelated_name = "keep-me.txt";

    for (name, mtime) in [(&stale_name, old_time), (&fresh_name, fresh_time), (&active_name, old_time)] {
        let p = lock_dir.join(name);
        let f = std::fs::OpenOptions::new().create_new(true).read(true).write(true).open(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        f.set_modified(mtime).unwrap();
    }
    let unrelated = lock_dir.join(unrelated_name);
    std::fs::write(&unrelated, b"keep").unwrap();
    std::fs::OpenOptions::new().write(true).open(&unrelated).unwrap().set_modified(old_time).unwrap();

    let victim = root.join("victim.txt");
    std::fs::write(&victim, b"do not delete").unwrap();
    symlink(&victim, lock_dir.join(&symlink_name)).unwrap();

    // Hold an exclusive OS flock on `active_name` despite its old mtime.
    let active_fd = super::open_verified_lock_file_in(&lock_dir, &active_name).unwrap();
    active_fd.try_lock().expect("acquire active flock");

    let removed = super::sweep_stale_write_locks_in_at(&lock_dir, super::DEFAULT_STALE_WRITE_LOCK_MAX_AGE, now).unwrap();
    assert_eq!(removed, 1, "only the old unlocked <sha256>.lock file should be removed");
    assert!(!lock_dir.join(&stale_name).exists(), "stale unlocked lock must be removed");
    assert!(lock_dir.join(&fresh_name).exists(), "fresh lock must be preserved");
    assert!(lock_dir.join(&active_name).exists(), "actively locked lockfile must never be removed");
    assert!(unrelated.exists(), "non-lock file must be preserved");
    assert!(std::fs::symlink_metadata(lock_dir.join(&symlink_name)).unwrap().file_type().is_symlink());
    assert!(victim.exists());

    // After releasing the active flock, a subsequent sweep prunes it cleanly.
    active_fd.unlock().unwrap();
    drop(active_fd);
    let removed_after_unlock = super::sweep_stale_write_locks_in(&lock_dir, super::DEFAULT_STALE_WRITE_LOCK_MAX_AGE).unwrap();
    assert_eq!(removed_after_unlock, 1);
    assert!(!lock_dir.join(&active_name).exists());

    // Permissive lock directory must be refused fail-closed.
    std::fs::set_permissions(&lock_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(super::sweep_stale_write_locks_in(&lock_dir, Duration::ZERO), Err(PlatformError::InvalidPath { .. })));

    std::fs::set_permissions(&lock_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn auto_sweep_cleans_sibling_stems_without_cooldown_starvation() {
    use std::time::{Duration, SystemTime};

    // Obtain a guaranteed-dead PID.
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

    let aged = SystemTime::now() - super::DEFAULT_STALE_TEMP_MAX_AGE - Duration::from_secs(60);

    // 1. `write_atomic`: writing `snapshot.pending.meta.json` must also sweep aged dead-PID
    //    `.snapshot.curvebook.tmp.<dead_pid>.1` so the 60s dir cooldown never starves sibling stems.
    let dir1 = temp_dir("auto-sweep-sibling-atomic");
    let stale_snap_tmp = dir1.join(format!(".snapshot.curvebook.tmp.{dead_pid}.1"));
    std::fs::write(&stale_snap_tmp, b"orphaned-snapshot").unwrap();
    std::fs::OpenOptions::new().write(true).open(&stale_snap_tmp).unwrap().set_modified(aged).unwrap();

    write_atomic(&dir1.join("snapshot.pending.meta.json"), b"{}").unwrap();
    assert!(!stale_snap_tmp.exists(), "write_atomic auto-sweep must clean sibling stems instead of starving them under 60s cooldown");
    let _ = std::fs::remove_dir_all(&dir1);

    // 2. `ConfinedDir::write_atomic_guarded`: same sibling-stem auto-sweep check + remove_file_if_exists + readonly overwrite.
    #[cfg(feature = "confined-fs")]
    {
        let dir2 = temp_dir("auto-sweep-sibling-confined");
        let stale_confined_tmp = dir2.join(format!(".other.curvebook.cbexp.{dead_pid}.2"));
        std::fs::write(&stale_confined_tmp, b"orphaned-export").unwrap();
        std::fs::OpenOptions::new().write(true).open(&stale_confined_tmp).unwrap().set_modified(aged).unwrap();

        let confined = crate::ConfinedDir::open_ambient(&dir2).unwrap();
        let guard = super::AtomicWriteGuard::default();
        let _ = confined.write_atomic_guarded(Path::new("trigger.json"), b"{}", &guard).unwrap();
        assert!(!stale_confined_tmp.exists(), "ConfinedDir auto-sweep must clean sibling stems across tags");

        // `remove_file_if_exists` distinguishes existing vs missing via typed ErrorKind::NotFound.
        assert!(confined.remove_file_if_exists(Path::new("trigger.json")).unwrap());
        assert!(!confined.remove_file_if_exists(Path::new("trigger.json")).unwrap());

        // `write_new_file` refuses overwriting an existing file without deleting it.
        confined.write_new_file(Path::new("fresh.bin"), b"v1").unwrap();
        assert!(confined.write_new_file(Path::new("fresh.bin"), b"v2").is_err());
        assert_eq!(std::fs::read(dir2.join("fresh.bin")).unwrap(), b"v1");

        // `write_atomic_guarded` with `refuse_readonly = false` overwrites read-only target cleanly.
        let ro_path = dir2.join("readonly.dat");
        std::fs::write(&ro_path, b"orig").unwrap();
        let mut perms = std::fs::metadata(&ro_path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&ro_path, perms).unwrap();
        let force_guard = super::AtomicWriteGuard::default().with_refuse_readonly(false);
        let _ = confined.write_atomic_guarded(Path::new("readonly.dat"), b"next", &force_guard).unwrap();
        assert_eq!(std::fs::read(&ro_path).unwrap(), b"next");
        super::hardening::set_readonly_best_effort(&ro_path, false);

        let _ = std::fs::remove_dir_all(&dir2);
    }
}
