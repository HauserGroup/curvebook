//! Regression tests covering `FA-SEC01-05`, `FA-SEC01-19`, `FA-SEC01-22`, and `FA-SEC01-23`
//! in `curvebook-platform`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use curvebook_platform::PlatformError;
use curvebook_platform::fs::write_atomic;
use curvebook_platform::sync::{LockError, Mutex, RwLock};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

fn fresh_test_dir(tag: &str) -> std::io::Result<PathBuf> {
    let base = std::env::var_os("CARGO_TARGET_TMPDIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = base.join(format!("cb-sec01-{tag}-{}-{seq}", std::process::id()));
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[test]
fn fa_sec01_05_wait_timeout_honored_when_warn_limit_exceeds_wait_timeout() {
    let wait_timeout = Duration::from_millis(45);
    let warn_limit = Duration::from_millis(600);

    let mu = Arc::new(Mutex::with_limits("fa-sec01-05-mutex", 42_u64, warn_limit, wait_timeout));
    let held_mu = mu.lock().expect("acquire mutex");
    let mu_clone = Arc::clone(&mu);
    let start = Instant::now();
    let err = thread::spawn(move || mu_clone.lock().map(|_| ())).join().expect("thread join").expect_err("must time out");
    let elapsed = start.elapsed();
    assert!(matches!(err, LockError::TimedOut { .. }), "expected TimedOut, got {err:?}");
    assert!(elapsed < Duration::from_millis(300), "mutex slept toward warn_limit ({warn_limit:?}): elapsed={elapsed:?}");
    drop(held_mu);

    let rw = Arc::new(RwLock::with_limits("fa-sec01-05-rwlock", 99_u64, warn_limit, wait_timeout));
    let held_w = rw.write().expect("acquire write");
    let rw_r = Arc::clone(&rw);
    let start_r = Instant::now();
    let err_r = thread::spawn(move || rw_r.read().map(|_| ())).join().expect("thread join").expect_err("read must time out");
    let elapsed_r = start_r.elapsed();
    assert!(matches!(err_r, LockError::TimedOut { .. }), "expected TimedOut, got {err_r:?}");
    assert!(elapsed_r < Duration::from_millis(300), "rwlock read slept toward warn_limit: elapsed={elapsed_r:?}");
    drop(held_w);

    let held_r = rw.read().expect("acquire read");
    let rw_w = Arc::clone(&rw);
    let start_w = Instant::now();
    let err_w = thread::spawn(move || rw_w.write().map(|_| ())).join().expect("thread join").expect_err("write must time out");
    let elapsed_w = start_w.elapsed();
    assert!(matches!(err_w, LockError::TimedOut { .. }), "expected TimedOut, got {err_w:?}");
    assert!(elapsed_w < Duration::from_millis(300), "rwlock write slept toward warn_limit: elapsed={elapsed_w:?}");
    drop(held_r);
}

#[test]
fn fa_sec01_19_waiting_on_registration_cleared_when_contention_callback_panics() {
    let m1 = Arc::new(
        Mutex::with_limits("fa-sec01-19-m1", 1_u32, Duration::from_millis(10), Duration::from_millis(400))
            .with_contention_callback(|_| panic!("intentional callback panic during wait")),
    );
    let m2 = Arc::new(Mutex::with_limits("fa-sec01-19-m2", 2_u32, Duration::from_millis(100), Duration::from_millis(500)));

    let (tx_b_locked, rx_b_locked) = std::sync::mpsc::channel();
    let (tx_b_unwound, rx_b_unwound) = std::sync::mpsc::channel();
    let g1 = m1.lock().expect("A locks m1");

    // Thread A holds m1; thread B holds m2 and tries to lock m1, panicking inside on_contention
    // and catching the unwind while still holding m2. Without RAII Drop cleanup of `waiting_on`,
    // thread B's stale wait edge triggers a false cycle when A locks m2.
    let m1_b = Arc::clone(&m1);
    let m2_b = Arc::clone(&m2);
    let handle_b = thread::spawn(move || {
        let g2 = m2_b.lock().expect("B locks m2");
        tx_b_locked.send(()).expect("notify A");
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m1_b.lock().map(|_| ())));
        assert!(res.is_err(), "contention callback panic should unwind out of lock()");
        tx_b_unwound.send(()).expect("notify unwound");
        thread::sleep(Duration::from_millis(30));
        drop(g2);
    });

    rx_b_locked.recv().expect("wait for B to hold m2");
    rx_b_unwound.recv().expect("wait for B contention panic unwind");
    let m2_lock_res = m2.lock();
    drop(g1);
    handle_b.join().expect("join B");
    assert!(m2_lock_res.is_ok(), "stale waiting_on edge caused false deadlock or error: {:?}", m2_lock_res.err());

    // Same regression check on RwLock write waiting on read holder.
    let r1 = Arc::new(
        RwLock::with_limits("fa-sec01-19-r1", 1_u32, Duration::from_millis(10), Duration::from_millis(400))
            .with_contention_callback(|_| panic!("intentional rwlock callback panic")),
    );
    let r2 = Arc::new(RwLock::with_limits("fa-sec01-19-r2", 2_u32, Duration::from_millis(100), Duration::from_millis(500)));

    let (tx_rb_locked, rx_rb_locked) = std::sync::mpsc::channel();
    let (tx_rb_unwound, rx_rb_unwound) = std::sync::mpsc::channel();
    let gr1 = r1.read().expect("A read-locks r1");
    let r1_b = Arc::clone(&r1);
    let r2_b = Arc::clone(&r2);
    let handle_rb = thread::spawn(move || {
        let g2 = r2_b.write().expect("B locks r2");
        tx_rb_locked.send(()).expect("notify A");
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| r1_b.write().map(|_| ())));
        assert!(res.is_err(), "contention callback panic should unwind out of write()");
        tx_rb_unwound.send(()).expect("notify unwound");
        thread::sleep(Duration::from_millis(30));
        drop(g2);
    });

    rx_rb_locked.recv().expect("wait for B to hold r2");
    rx_rb_unwound.recv().expect("wait for B rwlock panic unwind");
    let r2_res = r2.write();
    drop(gr1);
    handle_rb.join().expect("join B");
    assert!(r2_res.is_ok(), "stale RwLock waiting_on edge caused error: {:?}", r2_res.err());
}

#[test]
fn fa_sec01_22_platform_manifest_removes_unused_serde_dep() {
    let manifest = include_str!("../Cargo.toml");
    assert!(!manifest.contains("serde ="), "unused `serde` dependency must stay removed from platform/Cargo.toml");
}

#[test]
fn fa_sec01_23_write_atomic_rejects_directories_and_special_files() {
    let dir = fresh_test_dir("atomic-special").expect("create temp test dir");
    let sub_dir = dir.join("subdir");
    fs::create_dir_all(&sub_dir).expect("create subdir");

    let dir_err = write_atomic(&sub_dir, b"hello").expect_err("directory target must fail");
    assert!(matches!(dir_err, PlatformError::InvalidPath { .. }), "expected InvalidPath for directory, got {dir_err:?}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let fifo_path = dir.join("named.fifo");
        let status = std::process::Command::new("mkfifo").arg(&fifo_path).status().expect("spawn mkfifo");
        assert!(status.success(), "mkfifo failed");

        let fifo_err = write_atomic(&fifo_path, b"hello").expect_err("FIFO target must be rejected");
        assert!(matches!(fifo_err, PlatformError::InvalidPath { .. }), "expected InvalidPath for FIFO, got {fifo_err:?}");

        let symlink_to_fifo = dir.join("link_to_fifo");
        symlink(&fifo_path, &symlink_to_fifo).expect("create symlink to FIFO");
        let sym_fifo_err = write_atomic(&symlink_to_fifo, b"hello").expect_err("symlink to FIFO must be rejected");
        assert!(matches!(sym_fifo_err, PlatformError::InvalidPath { .. }), "expected InvalidPath for symlink to FIFO, got {sym_fifo_err:?}");

        let symlink_to_dir = dir.join("link_to_dir");
        symlink(&sub_dir, &symlink_to_dir).expect("create symlink to dir");
        let sym_dir_err = write_atomic(&symlink_to_dir, b"hello").expect_err("symlink to dir must be rejected");
        assert!(matches!(sym_dir_err, PlatformError::InvalidPath { .. }), "expected InvalidPath for symlink to dir, got {sym_dir_err:?}");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_atomic_refuses_readonly_target_without_temp_leak() {
    let dir = fresh_test_dir("atomic-readonly").expect("create temp test dir");
    let target = dir.join("locked.curvebook");
    write_atomic(&target, b"original-archive-bytes").expect("initial write");

    let mut perms = fs::metadata(&target).expect("metadata").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&target, perms).expect("set readonly");

    let err = write_atomic(&target, b"clobbered-bytes").expect_err("read-only target must be refused");
    assert!(matches!(err, PlatformError::ReadOnlyTarget { .. }), "expected ReadOnlyTarget, got {err:?}");
    assert_eq!(fs::read(&target).expect("read original"), b"original-archive-bytes");

    let entries: Vec<String> = fs::read_dir(&dir).expect("read dir").map(|e| e.expect("entry").file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(entries, vec![String::from("locked.curvebook")], "no .tmp. siblings may leak on readonly refusal");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o644));
    }
    #[cfg(not(unix))]
    {
        let mut rw = fs::metadata(&target).expect("metadata").permissions();
        rw.set_readonly(false);
        let _ = fs::set_permissions(&target, rw);
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_atomic_guarded_detects_external_modification_and_updates_fingerprint() {
    use curvebook_platform::{AtomicWriteGuard, FileFingerprint, write_atomic_guarded};

    let dir = fresh_test_dir("atomic-fingerprint").expect("create temp test dir");
    let target = dir.join("shared.curvebook");
    let fp1 = write_atomic_guarded(&target, b"version-1", &AtomicWriteGuard::default()).expect("write v1");
    let captured = FileFingerprint::capture(&target).expect("capture").expect("present");
    assert!(fp1.matches_on_disk(&captured));

    // Another writer replaces the file with different content.
    let fp2 = write_atomic_guarded(&target, b"version-2-from-peer", &AtomicWriteGuard::default()).expect("write v2");
    assert!(!fp1.matches_on_disk(&fp2));

    // Stale writer presenting fp1 must be refused before replacing v2 and without leaking temps.
    let stale_guard = AtomicWriteGuard::default().with_expected_fingerprint(Some(fp1));
    let err = write_atomic_guarded(&target, b"stale-overwrite", &stale_guard).expect_err("stale fingerprint must conflict");
    assert!(matches!(err, PlatformError::ModifiedExternally { .. }), "expected ModifiedExternally, got {err:?}");
    assert_eq!(fs::read(&target).expect("read v2"), b"version-2-from-peer");
    let entries: Vec<String> = fs::read_dir(&dir).expect("read dir").map(|e| e.expect("entry").file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(entries, vec![String::from("shared.curvebook")], "no .tmp. siblings may leak on conflict");

    // Explicit overwrite (no expected fingerprint) succeeds and returns a fresh matching fingerprint.
    let fp3 = write_atomic_guarded(&target, b"version-3-confirmed", &AtomicWriteGuard::default()).expect("write v3");
    assert_eq!(fs::read(&target).expect("read v3"), b"version-3-confirmed");
    let post = FileFingerprint::capture(&target).expect("capture v3").expect("present");
    assert!(fp3.matches_on_disk(&post));

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn create_dir_symlink(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<bool> {
    std::os::unix::fs::symlink(target, link)?;
    Ok(true)
}

#[cfg(windows)]
fn create_dir_symlink(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<bool> {
    match std::os::windows::fs::symlink_dir(target, link) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(unix)]
fn create_file_symlink(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<bool> {
    std::os::unix::fs::symlink(target, link)?;
    Ok(true)
}

#[cfg(windows)]
fn create_file_symlink(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<bool> {
    match std::os::windows::fs::symlink_file(target, link) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Ok(false),
        Err(err) => Err(err),
    }
}

#[test]
fn workdir_guard_blocks_ancestor_symlink_swap_between_resolve_and_read() {
    use curvebook_platform::WorkdirGuard;

    let root = fresh_test_dir("workdir-read-race").expect("create temp root");
    let workdir = root.join("workdir");
    let outside = root.join("outside");
    fs::create_dir_all(workdir.join("sub")).expect("mkdir workdir/sub");
    fs::create_dir_all(&outside).expect("mkdir outside");

    fs::write(workdir.join("sub/data.csv"), b"x,y\n1,2\n").expect("write inside file");
    let outside_sentinel = outside.join("data.csv");
    fs::write(&outside_sentinel, b"OUTSIDE_SENTINEL_SECRET").expect("write outside sentinel");

    let guard = WorkdirGuard::new(&workdir).expect("create WorkdirGuard");
    let resolved = guard.resolve("sub/data.csv").expect("initial resolve succeeds");
    let resolved_str = resolved.to_string_lossy().into_owned();

    // Swap allowed ancestor `workdir/sub` -> symlink pointing outside the workdir.
    fs::rename(workdir.join("sub"), workdir.join("sub_orig")).expect("rename sub");
    if !create_dir_symlink(&outside, &workdir.join("sub")).expect("create dir symlink") {
        let _ = fs::remove_dir_all(&root);
        return;
    }

    for candidate in ["sub/data.csv", resolved_str.as_str()] {
        let err = guard.read_regular_file_bytes(candidate, 4096).expect_err("read after ancestor swap must fail closed");
        assert!(matches!(err, PlatformError::PathEscape { .. }), "expected PathEscape for `{candidate}`, got {err:?}");
        assert!(!err.to_string().contains("OUTSIDE_SENTINEL_SECRET"));

        let err_opt = guard.read_regular_file_bytes_if_exists(candidate, 4096).expect_err("read_if_exists after swap must fail closed");
        assert!(matches!(err_opt, PlatformError::PathEscape { .. }), "expected PathEscape for `{candidate}`, got {err_opt:?}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn workdir_guard_blocks_ancestor_swap_before_temp_creation_and_before_rename() {
    use curvebook_platform::{AtomicWriteGuard, WorkdirGuard};

    let root = fresh_test_dir("workdir-write-race").expect("create temp root");
    let workdir = root.join("workdir");
    let outside = root.join("outside");
    fs::create_dir_all(workdir.join("sub")).expect("mkdir workdir/sub");
    fs::create_dir_all(&outside).expect("mkdir outside");

    fs::write(workdir.join("sub/existing.txt"), b"INSIDE_ORIG").expect("write inside target");
    let outside_existing = outside.join("existing.txt");
    fs::write(&outside_existing, b"OUTSIDE_ORIG").expect("write outside target");

    let guard = WorkdirGuard::new(&workdir).expect("create WorkdirGuard");

    // 1. Swap ancestor BEFORE temp creation (both existing target and nonexistent nested tail).
    let resolved_existing = guard.resolve("sub/existing.txt").expect("resolve existing");
    let resolved_new_tail = guard.resolve("sub/nested/brand_new.txt").expect("resolve nonexistent tail");

    fs::rename(workdir.join("sub"), workdir.join("sub_orig")).expect("move sub");
    if !create_dir_symlink(&outside, &workdir.join("sub")).expect("plant escaping dir symlink") {
        let _ = fs::remove_dir_all(&root);
        return;
    }

    let err_existing = guard
        .write_atomic_guarded(&resolved_existing.to_string_lossy(), b"ATTACK_EXISTING", &AtomicWriteGuard::default())
        .expect_err("write to existing target after ancestor swap must fail");
    assert!(matches!(err_existing, PlatformError::PathEscape { .. }), "got {err_existing:?}");
    assert_eq!(fs::read(&outside_existing).expect("read outside"), b"OUTSIDE_ORIG");

    let err_tail = guard
        .write_atomic_guarded(&resolved_new_tail.to_string_lossy(), b"ATTACK_NEW_TAIL", &AtomicWriteGuard::default())
        .expect_err("write to nonexistent tail after ancestor swap must fail");
    assert!(matches!(err_tail, PlatformError::PathEscape { .. }), "got {err_tail:?}");
    assert!(!outside.join("nested").exists(), "must not create directories outside workdir");

    // Restore real `workdir/sub` for pre-rename hook tests.
    #[cfg(unix)]
    fs::remove_file(workdir.join("sub")).expect("remove dir symlink");
    #[cfg(windows)]
    fs::remove_dir(workdir.join("sub")).expect("remove dir symlink");
    fs::rename(workdir.join("sub_orig"), workdir.join("sub")).expect("restore sub");

    // 2. Swap ancestor AFTER temp creation, right BEFORE rename.
    // On Unix, an open directory fd does not block `rename(2)`, so the anchored `parent_dir`
    // handle commits strictly inside the original verified directory inode (`sub_moved`),
    // never writing to `outside/existing.txt`.
    // On Windows, holding the anchored `parent_dir` handle prevents the kernel from renaming
    // `workdir/sub` at all (`ERROR_SHARING_VIOLATION`, os error 32), so the ancestor swap
    // is blocked by the OS and the commit lands safely in `workdir/sub/existing.txt`.
    #[cfg(unix)]
    {
        let wd_for_hook = workdir.clone();
        let out_for_hook = outside.clone();
        let _ = guard
            .write_atomic_guarded_with_hook("sub/existing.txt", b"ANCHORED_COMMIT", &AtomicWriteGuard::default(), move |_staged| {
                fs::rename(wd_for_hook.join("sub"), wd_for_hook.join("sub_moved"))?;
                let _ = create_dir_symlink(&out_for_hook, &wd_for_hook.join("sub"))?;
                Ok(())
            })
            .expect("anchored rename completes inside original verified directory inode");
        assert_eq!(fs::read(&outside_existing).expect("outside untouched"), b"OUTSIDE_ORIG");
        assert_eq!(fs::read(workdir.join("sub_moved/existing.txt")).expect("original dir updated"), b"ANCHORED_COMMIT");
        let outside_entries: Vec<String> =
            fs::read_dir(&outside).expect("list outside").map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(outside_entries, vec![String::from("existing.txt")], "no staged temp files may appear outside workdir");

        // Restore real `workdir/sub` for leaf-symlink swap test.
        fs::remove_file(workdir.join("sub")).expect("remove dir symlink");
        fs::rename(workdir.join("sub_moved"), workdir.join("sub")).expect("restore sub");
    }
    #[cfg(windows)]
    {
        let wd_for_hook = workdir.clone();
        let _ = guard
            .write_atomic_guarded_with_hook("sub/existing.txt", b"ANCHORED_COMMIT", &AtomicWriteGuard::default(), move |_staged| {
                let err = fs::rename(wd_for_hook.join("sub"), wd_for_hook.join("sub_moved"))
                    .expect_err("anchored directory handle must block ancestor rename on Windows");
                assert_eq!(err.raw_os_error(), Some(32), "expected ERROR_SHARING_VIOLATION (32), got {err:?}");
                Ok(())
            })
            .expect("anchored rename completes inside original verified directory");
        assert_eq!(fs::read(&outside_existing).expect("outside untouched"), b"OUTSIDE_ORIG");
        assert_eq!(fs::read(workdir.join("sub/existing.txt")).expect("original dir updated"), b"ANCHORED_COMMIT");
        let outside_entries: Vec<String> =
            fs::read_dir(&outside).expect("list outside").map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(outside_entries, vec![String::from("existing.txt")], "no staged temp files may appear outside workdir");
    }

    // 3. Swap leaf target itself to an outside symlink right BEFORE rename.
    let wd_for_leaf = workdir.clone();
    let out_file_for_leaf = outside_existing.clone();
    let leaf_res = guard.write_atomic_guarded_with_hook("sub/existing.txt", b"LEAF_RACE", &AtomicWriteGuard::default(), move |_staged| {
        fs::remove_file(wd_for_leaf.join("sub/existing.txt"))?;
        let _ = create_file_symlink(&out_file_for_leaf, &wd_for_leaf.join("sub/existing.txt"))?;
        Ok(())
    });
    assert!(matches!(leaf_res, Err(PlatformError::PathEscape { .. })), "leaf symlink swap before rename must fail closed, got {leaf_res:?}");
    assert_eq!(fs::read(&outside_existing).expect("outside still untouched"), b"OUTSIDE_ORIG");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn path_write_lock_serializes_symlinked_ancestors_allows_nested_children_and_evicts() {
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use curvebook_platform::{AtomicWriteGuard, ConfinedDir, acquire_path_write_lock, write_atomic_guarded};

    let root = fresh_test_dir("path-write-lock").expect("create temp root");
    let real_dir = root.join("real");
    fs::create_dir_all(&real_dir).expect("mkdir real");
    let alias_dir = root.join("alias");

    // 1. Pre-creation lock through symlinked ancestor serializes against canonical path (CB-269).
    if create_dir_symlink(&real_dir, &alias_dir).expect("create dir symlink") {
        let alias_target = alias_dir.join("new_project.curvebook");
        let real_target = real_dir.join("new_project.curvebook");

        let guard_pre = acquire_path_write_lock(&alias_target).expect("pre-creation lock via alias");
        let (entered_tx, entered_rx) = mpsc::channel();
        let (acquired_tx, acquired_rx) = mpsc::channel();
        let real_bg = real_target.clone();
        let waiter = std::thread::spawn(move || {
            entered_tx.send(()).unwrap();
            let _g = acquire_path_write_lock(&real_bg).expect("second thread acquires after release");
            acquired_tx.send(()).unwrap();
        });
        entered_rx.recv().unwrap();
        assert!(acquired_rx.recv_timeout(Duration::from_millis(60)).is_err(), "canonical path must block while pre-creation alias lock is held");
        drop(guard_pre);
        acquired_rx.recv_timeout(Duration::from_secs(5)).expect("waiter must acquire promptly after release");
        waiter.join().unwrap();

        // Write through alias, then confirm post-creation lock still serializes alias vs canonical.
        let _ = write_atomic_guarded(&alias_target, b"post-create", &AtomicWriteGuard::default()).expect("write via alias");
        let guard_post = acquire_path_write_lock(&real_target).expect("post-creation lock via canonical");
        let (done_tx, done_rx) = mpsc::channel();
        let alias_bg = alias_target.clone();
        let waiter2 = std::thread::spawn(move || {
            let _g = acquire_path_write_lock(&alias_bg).expect("alias lock after canonical release");
            done_tx.send(()).unwrap();
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(60)).is_err(), "alias path must block while post-creation canonical lock is held");
        drop(guard_post);
        done_rx.recv_timeout(Duration::from_secs(5)).expect("alias waiter must acquire after release");
        waiter2.join().unwrap();
    }

    // 2. Unstriped KeyedLockTable allows holding parent dir lock while atomically writing child files (CB-307 / CB-268).
    let unpacked_dir = root.join("study.curvebook.d");
    fs::create_dir_all(unpacked_dir.join(".curvebook.tx")).expect("mkdir unpacked");
    {
        let _dir_lock = acquire_path_write_lock(&unpacked_dir).expect("acquire unpacked root lock");
        // Same-thread re-entry on identical path fails cleanly instead of hanging.
        assert!(matches!(acquire_path_write_lock(&unpacked_dir), Err(PlatformError::Io { .. })));
        let _ = write_atomic_guarded(&unpacked_dir.join(".curvebook.tx/COMMITTING"), b"tx", &AtomicWriteGuard::default())
            .expect("nested tx marker write must not self-deadlock");
        let confined = ConfinedDir::open_ambient(&unpacked_dir).expect("open confined unpacked dir");
        let _ = confined
            .write_atomic_guarded(std::path::Path::new("manifest.json"), b"{}", &AtomicWriteGuard::default())
            .expect("nested ConfinedDir child write must not self-deadlock");
    }

    // 3. Repeated distinct paths succeed cleanly without leaks, and empty path is rejected.
    assert!(matches!(acquire_path_write_lock(std::path::Path::new("")), Err(PlatformError::InvalidPath { .. })));
    let many_dir = Arc::new(root.join("many"));
    fs::create_dir_all(&*many_dir).expect("mkdir many");
    for i in 0_usize..100 {
        let p = many_dir.join(format!("item-{i}.bin"));
        let _g = acquire_path_write_lock(&p).expect("acquire distinct path lock");
    }

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn private_secret_dir_and_file_harden_intermediate_ancestors_and_confined_staging() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    use std::sync::{Arc, Barrier};

    use curvebook_platform::{control_token_file_path, ensure_private_secret_dir, read_private_secret_file, write_private_secret_file};

    let root = fresh_test_dir("private-secret-hardening").expect("create temp root");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).expect("chmod root 0700");

    // 1. Intermediate symlink and permissive ancestor directories are refused.
    let target_real = root.join("real_dir");
    fs::create_dir(&target_real).expect("mkdir real_dir");
    fs::set_permissions(&target_real, fs::Permissions::from_mode(0o700)).expect("chmod real_dir");
    let link_ancestor = root.join("link_ancestor");
    assert!(create_dir_symlink(&target_real, &link_ancestor).expect("create symlink"));
    assert!(matches!(ensure_private_secret_dir(&link_ancestor.join("tokens")), Err(PlatformError::InvalidPath { .. })));
    assert!(!target_real.join("tokens").exists());

    let permissive_ancestor = root.join("permissive_ancestor");
    fs::create_dir(&permissive_ancestor).expect("mkdir permissive");
    fs::set_permissions(&permissive_ancestor, fs::Permissions::from_mode(0o777)).expect("chmod 0777");
    assert!(matches!(ensure_private_secret_dir(&permissive_ancestor.join("tokens")), Err(PlatformError::InvalidPath { .. })));
    assert!(!permissive_ancestor.join("tokens").exists());

    // 1b. User-owned 0o775 existing ancestor: group write is only safe when the group is the
    // user's single-user private group (standard Linux UPG umask 0002), where the missing child is
    // created strictly 0o700. A shared primary group (macOS `staff`, openSUSE `users`, an NSS-only
    // group) is refused. The expectation follows the predicate the code uses, not the OS (`CB-1124`).
    let upg_ancestor = root.join("upg_ancestor");
    fs::create_dir(&upg_ancestor).expect("mkdir upg_ancestor");
    fs::set_permissions(&upg_ancestor, fs::Permissions::from_mode(0o775)).expect("chmod 0775");
    let upg_tokens = upg_ancestor.join("tokens");
    let upg_meta = fs::symlink_metadata(&upg_ancestor).expect("lstat upg_ancestor");
    if !curvebook_platform::private_fs::allows_group_writable_ancestor(upg_meta.uid(), upg_meta.gid()) {
        assert!(matches!(ensure_private_secret_dir(&upg_tokens), Err(PlatformError::InvalidPath { .. })));
        assert!(!upg_tokens.exists());
    } else {
        ensure_private_secret_dir(&upg_tokens).expect("0775 user-owned existing ancestor must succeed");
        assert_eq!(fs::symlink_metadata(&upg_tokens).expect("lstat upg tokens").mode() & 0o777, 0o700);
    }

    // 2. Concurrent callers racing `AlreadyExists` all verify and succeed with 0o700 dirs.
    let raced_dir = Arc::new(root.join("raced").join("a").join("b"));
    let barrier = Arc::new(Barrier::new(6));
    let mut handles = Vec::new();
    for _ in 0..6 {
        let d = Arc::clone(&raced_dir);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            ensure_private_secret_dir(&d)
        }));
    }
    for h in handles {
        h.join().unwrap().expect("raced ensure_private_secret_dir must succeed");
    }
    for sub in [root.join("raced"), root.join("raced/a"), root.join("raced/a/b")] {
        assert_eq!(fs::symlink_metadata(&sub).expect("lstat").mode() & 0o777, 0o700);
    }

    // 3. Confined staging writes 0o600 token cleanly without temp leftovers and refuses symlink target.
    let token_path = control_token_file_path(&raced_dir, 4321);
    write_private_secret_file(&token_path, b"confined-secret-token").expect("write token");
    assert_eq!(fs::symlink_metadata(&token_path).expect("lstat token").mode() & 0o777, 0o600);
    assert_eq!(read_private_secret_file(&token_path, 128).expect("read token"), Some(b"confined-secret-token".to_vec()));
    let entries: Vec<String> = fs::read_dir(&*raced_dir).expect("readdir").map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(entries, vec![String::from("control-4321.token")]);

    let symlink_token = control_token_file_path(&raced_dir, 4322);
    assert!(create_file_symlink(&token_path, &symlink_token).expect("create file symlink"));
    assert!(matches!(write_private_secret_file(&symlink_token, b"overwrite-attempt"), Err(PlatformError::InvalidPath { .. })));
    assert_eq!(read_private_secret_file(&token_path, 128).expect("original untouched"), Some(b"confined-secret-token".to_vec()));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn confined_dir_open_regular_file_append_creates_private_file_and_refuses_symlinks_and_non_regular() {
    use curvebook_platform::ConfinedDir;
    use std::io::Write as _;
    use std::path::Path;

    let root = fresh_test_dir("confined-append").expect("create temp root");
    let log_dir = root.join("logs");
    let outside = root.join("outside");
    fs::create_dir_all(&log_dir).expect("mkdir logs");
    fs::create_dir_all(&outside).expect("mkdir outside");

    let victim = outside.join("victim.txt");
    fs::write(&victim, b"DO_NOT_TOUCH").expect("write victim");
    let sub_dir = log_dir.join("dir_target");
    fs::create_dir_all(&sub_dir).expect("mkdir dir_target");

    let confined = ConfinedDir::open_ambient(&log_dir).expect("open confined logs");

    // 1. Creates new file with private 0o600 permissions on Unix and appends cleanly.
    {
        let mut f = confined.open_regular_file_append(Path::new("startup.log")).expect("create append target");
        writeln!(f, "line-1").expect("write line 1");
    }
    {
        let mut f = confined.open_regular_file_append(Path::new("startup.log")).expect("reopen append target");
        writeln!(f, "line-2").expect("write line 2");
    }
    assert_eq!(fs::read_to_string(log_dir.join("startup.log")).expect("read log"), "line-1\nline-2\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::symlink_metadata(log_dir.join("startup.log")).expect("lstat startup.log").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "newly created append file must be 0o600, got {mode:04o}");
    }

    // 2. Refuses directory, escaping paths, symlinks, and Unix FIFOs.
    assert!(matches!(confined.open_regular_file_append(Path::new("dir_target")), Err(PlatformError::InvalidPath { .. })));
    assert!(matches!(confined.open_regular_file_append(Path::new("../outside/victim.txt")), Err(PlatformError::PathEscape { .. })));

    let sym_log = log_dir.join("sym.log");
    if create_file_symlink(&victim, &sym_log).expect("create file symlink") {
        let err = confined.open_regular_file_append(Path::new("sym.log")).expect_err("symlink append must fail");
        assert!(matches!(err, PlatformError::InvalidPath { .. }), "expected InvalidPath for symlink, got {err:?}");
        assert_eq!(fs::read(&victim).expect("victim untouched"), b"DO_NOT_TOUCH");
    }

    #[cfg(unix)]
    {
        let fifo_path = log_dir.join("pipe.log");
        let status = std::process::Command::new("mkfifo").arg(&fifo_path).status().expect("spawn mkfifo");
        assert!(status.success(), "mkfifo failed");
        let err = confined.open_regular_file_append(Path::new("pipe.log")).expect_err("FIFO append must fail");
        assert!(matches!(err, PlatformError::InvalidPath { .. }), "expected InvalidPath for FIFO, got {err:?}");
    }

    // 3. `open_regular_file_lock` supports advisory `File::try_lock()` across platforms (including Windows).
    {
        let first = confined.open_regular_file_lock(Path::new("startup.lock")).expect("open first lock handle");
        first.try_lock().expect("acquire exclusive advisory lock");
        let second = confined.open_regular_file_lock(Path::new("startup.lock")).expect("open second lock handle");
        assert!(matches!(second.try_lock(), Err(std::fs::TryLockError::WouldBlock)), "second handle must see WouldBlock while first lock is held");
        drop(first);
        second.try_lock().expect("second handle must acquire lock after first drops");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn workdir_guard_rejects_symlink_escape_with_trailing_slash_or_dot() {
    use curvebook_platform::{PathResolver, WorkdirGuard};
    use serde_json::json;

    let root = fresh_test_dir("workdir_trailing_slash").expect("fresh_test_dir");
    let workdir = root.join("workdir");
    let outside = root.join("outside");
    fs::create_dir_all(&workdir).expect("mkdir workdir");
    fs::create_dir_all(&outside).expect("mkdir outside");

    let secret = outside.join("secret.txt");
    fs::write(&secret, b"TOP_SECRET").expect("write secret");
    let missing_outside = outside.join("future.txt");

    let escape_link = workdir.join("escape");
    let dangling_link = workdir.join("dangling");
    if create_file_symlink(&secret, &escape_link).expect("symlink escape")
        && create_file_symlink(&missing_outside, &dangling_link).expect("symlink dangling")
    {
        let guard = WorkdirGuard::new(&workdir).expect("create workdir guard");
        for hostile in ["escape/", "escape/.", "escape/./", "escape/sub", "dangling/", "dangling/.", "dangling/sub"] {
            let err = guard.resolve(hostile).expect_err(&format!("expected PathEscape for `{hostile}`"));
            assert!(matches!(err, PlatformError::PathEscape { .. }), "expected PathEscape for `{hostile}`, got {err:?}");

            let resolver = PathResolver::Sandboxed(guard.clone());
            let mut params = json!({ "path": hostile });
            let sanitize_err = resolver.sanitize_params(&mut params).expect_err(&format!("sanitize_params must reject `{hostile}`"));
            assert!(
                matches!(sanitize_err, PlatformError::PathEscape { .. }),
                "expected PathEscape from sanitize_params for `{hostile}`, got {sanitize_err:?}"
            );
        }
    }

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn open_regular_file_readonly_rejects_unix_fifo_without_blocking() {
    use curvebook_platform::fs::open_regular_file_readonly;

    let root = fresh_test_dir("readonly_fifo").expect("fresh_test_dir");
    let fifo_path = root.join("pipe.dat");
    let status = std::process::Command::new("mkfifo").arg(&fifo_path).status().expect("spawn mkfifo");
    assert!(status.success(), "mkfifo failed");

    let err = open_regular_file_readonly(&fifo_path).expect_err("FIFO must be rejected without blocking");
    assert!(matches!(err, PlatformError::InvalidPath { .. }), "expected InvalidPath for FIFO, got {err:?}");

    let sym_fifo = root.join("sym_pipe.dat");
    if create_file_symlink(&fifo_path, &sym_fifo).expect("symlink fifo") {
        let sym_err = open_regular_file_readonly(&sym_fifo).expect_err("symlink to FIFO must be rejected without blocking");
        assert!(matches!(sym_err, PlatformError::InvalidPath { .. }), "expected InvalidPath for symlinked FIFO, got {sym_err:?}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn confined_dir_readonly_checks_report_absent_writable_and_readonly_entries() {
    use std::path::Path;

    use curvebook_platform::confined_fs::ConfinedDir;

    let root = fresh_test_dir("confined_readonly_checks").expect("fresh_test_dir");
    let confined = ConfinedDir::open_ambient(&root).expect("open confined dir");

    let rw_path = root.join("rw.txt");
    let ro_path = root.join("ro.txt");
    fs::write(&rw_path, b"rw").expect("write rw");
    fs::write(&ro_path, b"ro").expect("write ro");

    let mut perms = fs::metadata(&ro_path).expect("meta ro").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ro_path, perms).expect("set readonly");

    assert_eq!(confined.is_readonly_if_exists(Path::new("missing.txt")).expect("missing"), None);
    assert_eq!(confined.is_readonly_if_exists(Path::new("rw.txt")).expect("rw"), Some(false));
    assert_eq!(confined.is_readonly_if_exists(Path::new("ro.txt")).expect("ro"), Some(true));

    let rw_meta = confined.symlink_metadata_if_exists(Path::new("rw.txt")).expect("rw meta").expect("rw exists");
    let ro_meta = confined.symlink_metadata_if_exists(Path::new("ro.txt")).expect("ro meta").expect("ro exists");
    assert!(!rw_meta.permissions.readonly(), "writable file must not report readonly");
    assert!(ro_meta.permissions.readonly(), "read-only file must report readonly");

    let escape = confined.is_readonly_if_exists(Path::new("../escape.txt")).expect_err("escape must fail");
    assert!(matches!(escape, PlatformError::PathEscape { .. }), "expected PathEscape, got {escape:?}");

    let escape_link = root.join("escape_link");
    if create_file_symlink(Path::new("../outside_secret.txt"), &escape_link).expect("create escape symlink") {
        let link_err = confined.is_readonly_if_exists(Path::new("escape_link")).expect_err("escaping symlink must fail");
        assert!(matches!(link_err, PlatformError::PathEscape { .. }), "expected PathEscape, got {link_err:?}");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(&ro_path, fs::Permissions::from_mode(0o644));
    }
    #[cfg(not(unix))]
    {
        let mut restore = fs::metadata(&ro_path).expect("meta restore").permissions();
        restore.set_readonly(false);
        let _ = fs::set_permissions(&ro_path, restore);
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn confined_dir_verify_contained_rejects_escapes_and_dangling_symlinks() {
    use std::path::Path;

    use curvebook_platform::confined_fs::ConfinedDir;

    let root = fresh_test_dir("confined_verify_contained").expect("fresh_test_dir");
    let workdir = root.join("workdir");
    let outside = root.join("outside");
    fs::create_dir_all(&workdir).expect("mkdir workdir");
    fs::create_dir_all(&outside).expect("mkdir outside");

    let inside_file = workdir.join("inside.txt");
    let outside_file = outside.join("secret.txt");
    fs::write(&inside_file, b"ok").expect("write inside");
    fs::write(&outside_file, b"secret").expect("write outside");

    let confined = ConfinedDir::open_ambient(&workdir).expect("open confined dir");
    confined.verify_contained(Path::new("inside.txt")).expect("inside file is contained");

    let traversal = confined.verify_contained(Path::new("../outside/secret.txt")).expect_err("parent traversal must fail");
    assert!(matches!(traversal, PlatformError::PathEscape { .. }), "expected PathEscape, got {traversal:?}");

    let empty = confined.verify_contained(Path::new("")).expect_err("empty path must fail");
    assert!(matches!(empty, PlatformError::InvalidPath { .. }), "expected InvalidPath, got {empty:?}");

    let ok_link = workdir.join("ok_link");
    if create_file_symlink(Path::new("inside.txt"), &ok_link).expect("create ok symlink") {
        confined.verify_contained(Path::new("ok_link")).expect("relative in-tree symlink is contained");
    }

    let escape_link = workdir.join("escape_link");
    if create_file_symlink(&outside_file, &escape_link).expect("create escape symlink") {
        let err = confined.verify_contained(Path::new("escape_link")).expect_err("escaping symlink must fail");
        assert!(matches!(err, PlatformError::PathEscape { .. }), "expected PathEscape, got {err:?}");
    }

    let dangling_link = workdir.join("dangling_link");
    if create_file_symlink(&outside.join("missing.txt"), &dangling_link).expect("create dangling symlink") {
        let err = confined.verify_contained(Path::new("dangling_link")).expect_err("dangling symlink must fail");
        assert!(matches!(err, PlatformError::PathEscape { .. }), "expected PathEscape, got {err:?}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn confined_dir_resolve_anchored_write_parent_isolates_symlink_dir_and_readonly_guards() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::path::Path;

    use curvebook_platform::{AtomicWriteGuard, ConfinedDir};

    let root = fresh_test_dir("confined_write_parent").expect("fresh_test_dir");
    let workdir = root.join("workdir");
    let outside = root.join("outside");
    let nested = workdir.join("nested");
    let existing_dir = workdir.join("existing_dir");
    fs::create_dir_all(&nested).expect("mkdir nested");
    fs::create_dir_all(&existing_dir).expect("mkdir existing_dir");
    fs::create_dir_all(&outside).expect("mkdir outside");

    let top_file = workdir.join("top.txt");
    let nested_file = nested.join("target.txt");
    let nested_ro = nested.join("readonly.txt");
    let outside_file = outside.join("secret.txt");
    fs::write(&top_file, b"top-v1").expect("write top");
    fs::write(&nested_file, b"nested-v1").expect("write nested");
    fs::write(&nested_ro, b"ro-v1").expect("write ro");
    fs::set_permissions(&nested_ro, fs::Permissions::from_mode(0o444)).expect("chmod ro");
    fs::write(&outside_file, b"outside").expect("write outside");

    let link_top = workdir.join("link_top.txt");
    let link_nested = workdir.join("link_nested.txt");
    let link_dir = workdir.join("link_dir");
    let link_ro = workdir.join("link_ro.txt");
    let link_escape = workdir.join("link_escape.txt");
    let link_dangling = workdir.join("link_dangling.txt");
    symlink("top.txt", &link_top).expect("symlink top");
    symlink("nested/target.txt", &link_nested).expect("symlink nested");
    symlink("existing_dir", &link_dir).expect("symlink dir");
    symlink("nested/readonly.txt", &link_ro).expect("symlink ro");
    symlink(&outside_file, &link_escape).expect("symlink escape");
    symlink("nested/does-not-exist.txt", &link_dangling).expect("symlink dangling");

    let confined = ConfinedDir::open_ambient(&workdir).expect("open confined dir");
    let strict_guard = AtomicWriteGuard { refuse_readonly: true, ..AtomicWriteGuard::default() };
    let force_guard = AtomicWriteGuard { refuse_readonly: false, ..AtomicWriteGuard::default() };

    // 1. Direct non-symlink directory target is rejected before symlink canonicalization.
    let dir_err = confined.write_atomic_guarded(Path::new("existing_dir"), b"nope", &strict_guard).expect_err("dir must fail");
    assert!(
        matches!(dir_err, PlatformError::InvalidPath { ref reason } if reason.contains("exists and is not a regular file")),
        "expected direct non-regular error, got {dir_err:?}"
    );

    // 2. Symlink to top-level writable regular file writes through to `top.txt` and preserves symlink.
    confined.write_atomic_guarded(Path::new("link_top.txt"), b"top-v2", &strict_guard).expect("write via top symlink");
    assert!(fs::symlink_metadata(&link_top).expect("lstat link_top").file_type().is_symlink());
    assert_eq!(fs::read(&top_file).expect("read top"), b"top-v2");

    // 3. Symlink to nested writable regular file opens `nested` parent and writes `nested/target.txt` (not root `target.txt`).
    confined.write_atomic_guarded(Path::new("link_nested.txt"), b"nested-v2", &strict_guard).expect("write via nested symlink");
    assert!(fs::symlink_metadata(&link_nested).expect("lstat link_nested").file_type().is_symlink());
    assert_eq!(fs::read(&nested_file).expect("read nested"), b"nested-v2");
    assert!(!workdir.join("target.txt").exists(), "symlink write must target nested/target.txt, not root");

    // 4. Symlink resolving to an in-tree directory is rejected with the symlink-resolved non-regular error.
    let link_dir_err = confined.write_atomic_guarded(Path::new("link_dir"), b"nope", &strict_guard).expect_err("symlink to dir must fail");
    assert!(
        matches!(link_dir_err, PlatformError::InvalidPath { ref reason } if reason.contains("resolves to a non-regular file")),
        "expected symlink non-regular error, got {link_dir_err:?}"
    );

    // 5. Symlink resolving to a read-only target: refused when refuse_readonly=true, allowed when refuse_readonly=false.
    let ro_err = confined.write_atomic_guarded(Path::new("link_ro.txt"), b"ro-v2", &strict_guard).expect_err("readonly symlink must fail");
    assert!(matches!(ro_err, PlatformError::ReadOnlyTarget { .. }), "expected ReadOnlyTarget, got {ro_err:?}");
    assert_eq!(fs::read(&nested_ro).expect("read ro"), b"ro-v1");

    confined.write_atomic_guarded(Path::new("link_ro.txt"), b"ro-v2", &force_guard).expect("force write through readonly symlink");
    assert_eq!(fs::read(&nested_ro).expect("read ro after force"), b"ro-v2");

    // 6. Symlink escaping confined root or dangling is rejected with PathEscape.
    let esc_err = confined.write_atomic_guarded(Path::new("link_escape.txt"), b"nope", &strict_guard).expect_err("escape symlink must fail");
    assert!(matches!(esc_err, PlatformError::PathEscape { .. }), "expected PathEscape, got {esc_err:?}");
    assert_eq!(fs::read(&outside_file).expect("read outside"), b"outside");

    let dang_err = confined.write_atomic_guarded(Path::new("link_dangling.txt"), b"nope", &strict_guard).expect_err("dangling symlink must fail");
    assert!(matches!(dang_err, PlatformError::PathEscape { .. }), "expected PathEscape, got {dang_err:?}");

    let _ = fs::set_permissions(&nested_ro, fs::Permissions::from_mode(0o644));
    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn confined_dir_write_atomic_preserves_restrictive_and_custom_permissions() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use curvebook_platform::{AtomicWriteGuard, ConfinedDir};

    let root = fresh_test_dir("confined_perms_preserve").expect("fresh_test_dir");
    let confined = ConfinedDir::open_ambient(&root).expect("open confined dir");
    let guard = AtomicWriteGuard::default();

    // Create with restrictive 0o600 mode (matching staging mode -> exercises no-op chmod skip).
    let secret = root.join("secret.curvebook");
    fs::write(&secret, b"v1").expect("write secret");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).expect("chmod 0600");
    confined.write_atomic_guarded(Path::new("secret.curvebook"), b"v2", &guard).expect("atomic overwrite 0600");
    assert_eq!(fs::read(&secret).expect("read secret"), b"v2");
    assert_eq!(fs::metadata(&secret).expect("meta secret").permissions().mode() & 0o777, 0o600);

    // Create with 0o640 mode (differs from 0o600 staging mode -> exercises chmod update).
    let group_file = root.join("group.curvebook");
    fs::write(&group_file, b"g1").expect("write group");
    fs::set_permissions(&group_file, fs::Permissions::from_mode(0o640)).expect("chmod 0640");
    confined.write_atomic_guarded(Path::new("group.curvebook"), b"g2", &guard).expect("atomic overwrite 0640");
    assert_eq!(fs::read(&group_file).expect("read group"), b"g2");
    assert_eq!(fs::metadata(&group_file).expect("meta group").permissions().mode() & 0o777, 0o640);

    let _ = fs::remove_dir_all(&root);
}
