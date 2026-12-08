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
    // Anchored `parent_dir` handle commits strictly inside the original verified directory inode
    // (`sub_moved`), never writing to `outside/existing.txt`.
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
    #[cfg(unix)]
    fs::remove_file(workdir.join("sub")).expect("remove dir symlink");
    #[cfg(windows)]
    fs::remove_dir(workdir.join("sub")).expect("remove dir symlink");
    fs::rename(workdir.join("sub_moved"), workdir.join("sub")).expect("restore sub");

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
