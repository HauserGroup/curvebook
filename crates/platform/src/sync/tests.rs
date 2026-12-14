use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::time::{Duration, Instant};

use super::{ContentionReport, KeyedLockTable, LockError, Mutex, RwLock, TryLockError, total_contention_reports};

#[test]
fn self_reentry_on_mutex_and_rwlock_returns_would_deadlock() {
    let mu = Mutex::named("test.reentry.mutex", 10_u32);
    {
        let _guard = mu.lock().unwrap();
        let err = mu.lock().unwrap_err();
        assert!(matches!(err, LockError::WouldDeadlock { ref lock_name, ref cycle } if lock_name == "test.reentry.mutex" && !cycle.is_empty()));
        assert!(matches!(mu.try_lock(), Err(TryLockError::WouldDeadlock { .. })));
    }
    assert_eq!(*mu.lock().unwrap(), 10);

    let rw = RwLock::named("test.reentry.rwlock", 20_u32);
    {
        let _w = rw.write().unwrap();
        assert!(matches!(rw.write(), Err(LockError::WouldDeadlock { ref lock_name, .. }) if lock_name == "test.reentry.rwlock"));
        assert!(matches!(rw.read(), Err(LockError::WouldDeadlock { ref lock_name, .. }) if lock_name == "test.reentry.rwlock"));
        assert!(matches!(rw.try_write(), Err(TryLockError::WouldDeadlock { .. })));
        assert!(matches!(rw.try_read(), Err(TryLockError::WouldDeadlock { .. })));
    }
    {
        let _r = rw.read().unwrap();
        assert!(matches!(rw.write(), Err(LockError::WouldDeadlock { ref lock_name, .. }) if lock_name == "test.reentry.rwlock"));
        assert!(matches!(rw.try_write(), Err(TryLockError::WouldDeadlock { .. })));
        // Uncontended compatible shared read succeeds without blocking.
        let r2 = rw.read().unwrap();
        assert_eq!(*r2, 20);
    }
    assert_eq!(*rw.write().unwrap(), 20);
}

#[test]
fn rwlock_reentrant_read_while_writer_waits_returns_would_deadlock() {
    let rw = Arc::new(RwLock::with_limits("test.rw.reentrant_with_writer", 7_u32, Duration::from_secs(2), Duration::from_secs(5)));
    let r1 = rw.read().unwrap();

    let (writer_entered_tx, writer_entered_rx) = mpsc::channel();
    let rw_bg = Arc::clone(&rw);
    let writer_handle = std::thread::spawn(move || {
        writer_entered_tx.send(()).unwrap();
        let mut w = rw_bg.write().unwrap();
        *w = 99;
    });
    writer_entered_rx.recv().unwrap();

    // Wait until the background writer registers its `waiting_on` edge before re-entering `read()`.
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut saw_deadlock = false;
    while Instant::now() < deadline {
        match rw.read() {
            Err(LockError::WouldDeadlock { .. }) => {
                saw_deadlock = true;
                break;
            }
            Ok(r2) => {
                drop(r2);
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(other) => panic!("unexpected error waiting for writer registration: {other}"),
        }
    }
    assert!(saw_deadlock, "re-entering read() while a writer waits must return WouldDeadlock");
    drop(r1);
    writer_handle.join().unwrap();
    assert_eq!(*rw.read().unwrap(), 99);
}

#[test]
fn two_thread_ab_ba_mutex_cycle_returns_would_deadlock_without_hanging() {
    let a = Arc::new(Mutex::with_limits("cycle.alpha", 1_u32, Duration::from_secs(2), Duration::from_secs(5)));
    let b = Arc::new(Mutex::with_limits("cycle.beta", 2_u32, Duration::from_secs(2), Duration::from_secs(5)));
    let barrier = Arc::new(Barrier::new(2));

    let a1 = Arc::clone(&a);
    let b1 = Arc::clone(&b);
    let bar1 = Arc::clone(&barrier);
    let t1 = std::thread::spawn(move || {
        let _ga = a1.lock().unwrap();
        bar1.wait();
        b1.lock().map(|gb| *gb)
    });

    let a2 = Arc::clone(&a);
    let b2 = Arc::clone(&b);
    let bar2 = Arc::clone(&barrier);
    let t2 = std::thread::spawn(move || {
        let _gb = b2.lock().unwrap();
        bar2.wait();
        a2.lock().map(|ga| *ga)
    });

    let start = Instant::now();
    let r1 = t1.join().unwrap();
    let r2 = t2.join().unwrap();
    let elapsed = start.elapsed();

    assert!(elapsed < Duration::from_secs(2), "cycle detection took too long ({elapsed:?}), likely timed out instead of detecting cycle");
    match (r1, r2) {
        (Ok(2), Err(LockError::WouldDeadlock { lock_name, cycle })) => {
            assert_eq!(lock_name, "cycle.alpha");
            assert!(cycle.len() >= 3, "expected cycle path, got {cycle:?}");
        }
        (Err(LockError::WouldDeadlock { lock_name, cycle }), Ok(1)) => {
            assert_eq!(lock_name, "cycle.beta");
            assert!(cycle.len() >= 3, "expected cycle path, got {cycle:?}");
        }
        other => panic!("expected one thread to succeed after the other returned WouldDeadlock, got {other:?}"),
    }
}

#[test]
fn two_thread_ab_ba_rwlock_cycle_returns_would_deadlock_without_hanging() {
    let a = Arc::new(RwLock::with_limits("cycle.rw.alpha", 10_u32, Duration::from_secs(2), Duration::from_secs(5)));
    let b = Arc::new(RwLock::with_limits("cycle.rw.beta", 20_u32, Duration::from_secs(2), Duration::from_secs(5)));
    let barrier = Arc::new(Barrier::new(2));

    let a1 = Arc::clone(&a);
    let b1 = Arc::clone(&b);
    let bar1 = Arc::clone(&barrier);
    let t1 = std::thread::spawn(move || {
        let _ga = a1.read().unwrap();
        bar1.wait();
        b1.write().map(|mut gb| {
            *gb += 1;
            *gb
        })
    });

    let a2 = Arc::clone(&a);
    let b2 = Arc::clone(&b);
    let bar2 = Arc::clone(&barrier);
    let t2 = std::thread::spawn(move || {
        let _gb = b2.read().unwrap();
        bar2.wait();
        a2.write().map(|mut ga| {
            *ga += 1;
            *ga
        })
    });

    let start = Instant::now();
    let r1 = t1.join().unwrap();
    let r2 = t2.join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(
        matches!((&r1, &r2), (Ok(_), Err(LockError::WouldDeadlock { .. })) | (Err(LockError::WouldDeadlock { .. }), Ok(_))),
        "expected one Ok and one WouldDeadlock, got ({r1:?}, {r2:?})"
    );
}

#[test]
fn labelled_long_job_is_waited_for_past_normal_limit_without_cutoff() {
    let mu = Arc::new(Mutex::with_limits("test.long_job.mutex", 0_u32, Duration::from_millis(10), Duration::from_millis(35)));
    let rw = Arc::new(RwLock::with_limits("test.long_job.rwlock", 0_u32, Duration::from_millis(10), Duration::from_millis(35)));

    // 1. Mutex long job held past 2.5x normal wait_timeout.
    let waiter_started = Arc::new(AtomicBool::new(false));
    let waiter_started_bg = Arc::clone(&waiter_started);
    let mu_holder = Arc::clone(&mu);
    let (locked_tx, locked_rx) = mpsc::channel();
    let h_mu = std::thread::spawn(move || {
        let mut guard = mu_holder.lock_long_job().unwrap();
        locked_tx.send(()).unwrap();
        while !waiter_started_bg.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(90));
        *guard = 42;
    });
    locked_rx.recv().unwrap();
    waiter_started.store(true, Ordering::Release);
    let val = *mu.lock().unwrap();
    assert_eq!(val, 42);
    assert_eq!(mu.contention_reports(), 0, "long-job holder must not emit spurious contention reports");
    h_mu.join().unwrap();

    // 2. RwLock write_long_job waited on by read().
    let rw_waiter_started = Arc::new(AtomicBool::new(false));
    let rw_waiter_started_bg = Arc::clone(&rw_waiter_started);
    let rw_holder = Arc::clone(&rw);
    let (rw_locked_tx, rw_locked_rx) = mpsc::channel();
    let h_rw = std::thread::spawn(move || {
        let mut guard = rw_holder.write_long_job().unwrap();
        rw_locked_tx.send(()).unwrap();
        while !rw_waiter_started_bg.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(90));
        *guard = 77;
    });
    rw_locked_rx.recv().unwrap();
    rw_waiter_started.store(true, Ordering::Release);
    assert_eq!(*rw.read().unwrap(), 77);
    assert_eq!(rw.contention_reports(), 0);
    h_rw.join().unwrap();
}

#[test]
fn poisoning_detection_and_recovery_on_mutex_and_rwlock() {
    let mu = Arc::new(Mutex::named("test.poison.mutex", 5_u32));
    let mu_bg = Arc::clone(&mu);
    let join = std::thread::spawn(move || {
        let mut g = mu_bg.lock().unwrap();
        *g = 11;
        panic!("simulated panic while holding mutex");
    });
    assert!(join.join().is_err());
    assert!(mu.is_poisoned());
    assert!(matches!(mu.lock(), Err(LockError::Poisoned { ref lock_name }) if lock_name == "test.poison.mutex"));
    assert!(matches!(mu.try_lock(), Err(TryLockError::Poisoned { ref lock_name }) if lock_name == "test.poison.mutex"));
    {
        let mut recovered = mu.lock_or_recover().unwrap();
        assert_eq!(*recovered, 11);
        *recovered = 12;
    }
    mu.clear_poison();
    assert!(!mu.is_poisoned());
    assert_eq!(*mu.lock().unwrap(), 12);

    let rw = Arc::new(RwLock::named("test.poison.rwlock", 100_u32));
    let rw_bg = Arc::clone(&rw);
    let join_rw = std::thread::spawn(move || {
        let mut g = rw_bg.write().unwrap();
        *g = 200;
        panic!("simulated panic while holding rwlock write");
    });
    assert!(join_rw.join().is_err());
    assert!(rw.is_poisoned());
    assert!(matches!(rw.read(), Err(LockError::Poisoned { ref lock_name }) if lock_name == "test.poison.rwlock"));
    assert!(matches!(rw.write(), Err(LockError::Poisoned { ref lock_name }) if lock_name == "test.poison.rwlock"));
    assert_eq!(*rw.read_or_recover().unwrap(), 200);
    {
        let mut recovered_w = rw.write_or_recover().unwrap();
        *recovered_w = 300;
    }
    rw.clear_poison();
    assert!(!rw.is_poisoned());
    assert_eq!(*rw.read().unwrap(), 300);
}

#[test]
fn warn_limit_emits_single_contention_report_before_wait_timeout() {
    let reports: Arc<Mutex<Vec<ContentionReport>>> = Arc::new(Mutex::named("test.captured_reports", Vec::new()));
    let reports_cb = Arc::clone(&reports);
    let (warned_tx, warned_rx) = mpsc::channel();
    let warned_tx = Arc::new(warned_tx);

    // Large wait_timeout (2s) so holder releases deterministically as soon as warn_limit (15ms) triggers.
    let mu = Arc::new(
        Mutex::with_limits("test.limits.warn_only", 1_u32, Duration::from_millis(15), Duration::from_secs(2)).with_contention_callback(move |rep| {
            if let Ok(mut guard) = reports_cb.lock() {
                guard.push(rep.clone());
            }
            let _ = warned_tx.send(());
        }),
    );

    let total_before = total_contention_reports();
    let (locked_tx, locked_rx) = mpsc::channel();
    let mu_bg = Arc::clone(&mu);
    let holder = std::thread::Builder::new()
        .name(String::from("warn-holder"))
        .spawn(move || {
            let mut g = mu_bg.lock().unwrap();
            locked_tx.send(()).unwrap();
            warned_rx.recv().unwrap();
            *g = 9;
        })
        .unwrap();

    locked_rx.recv().unwrap();
    assert_eq!(*mu.lock().unwrap(), 9);
    holder.join().unwrap();

    assert_eq!(mu.contention_reports(), 1);
    assert!(total_contention_reports() > total_before);
    let captured = reports.lock().unwrap();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].lock_name, "test.limits.warn_only");
    assert!(captured[0].holder_threads.iter().any(|h| h.contains("warn-holder")));
}

#[test]
fn wait_timeout_fails_with_timed_out_after_single_contention_report() {
    let report_count = Arc::new(AtomicUsize::new(0));
    let report_count_cb = Arc::clone(&report_count);
    let mu = Arc::new(
        Mutex::with_limits("test.limits.timeout_mutex", 0_u32, Duration::from_millis(15), Duration::from_millis(50)).with_contention_callback(
            move |_| {
                report_count_cb.fetch_add(1, Ordering::Relaxed);
            },
        ),
    );

    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let mu_bg = Arc::clone(&mu);
    let holder = std::thread::spawn(move || {
        let mut g = mu_bg.lock().unwrap();
        locked_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        *g = 55;
    });

    locked_rx.recv().unwrap();
    let err = mu.lock().unwrap_err();
    assert!(matches!(err, LockError::TimedOut { ref lock_name, wait_ms } if lock_name == "test.limits.timeout_mutex" && wait_ms >= 40));
    assert_eq!(mu.contention_reports(), 1, "exactly one contention report per timed-out wait");
    assert_eq!(report_count.load(Ordering::Relaxed), 1);

    release_tx.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(*mu.lock().unwrap(), 55);

    // Same limits contract on RwLock write-held / read-waiter.
    let rw_reports = Arc::new(AtomicUsize::new(0));
    let rw_reports_cb = Arc::clone(&rw_reports);
    let rw = Arc::new(
        RwLock::with_limits("test.limits.timeout_rwlock", 0_u32, Duration::from_millis(15), Duration::from_millis(50)).with_contention_callback(
            move |_| {
                rw_reports_cb.fetch_add(1, Ordering::Relaxed);
            },
        ),
    );
    let (rw_locked_tx, rw_locked_rx) = mpsc::channel();
    let (rw_release_tx, rw_release_rx) = mpsc::channel();
    let rw_bg = Arc::clone(&rw);
    let rw_holder = std::thread::spawn(move || {
        let mut g = rw_bg.write().unwrap();
        rw_locked_tx.send(()).unwrap();
        rw_release_rx.recv().unwrap();
        *g = 88;
    });
    rw_locked_rx.recv().unwrap();
    let rw_err = rw.read().unwrap_err();
    assert!(matches!(rw_err, LockError::TimedOut { ref lock_name, wait_ms } if lock_name == "test.limits.timeout_rwlock" && wait_ms >= 40));
    assert_eq!(rw.contention_reports(), 1);
    assert_eq!(rw_reports.load(Ordering::Relaxed), 1);
    rw_release_tx.send(()).unwrap();
    rw_holder.join().unwrap();
    assert_eq!(*rw.read().unwrap(), 88);
}

#[test]
fn on_contention_acquiring_contended_lock_preserves_outer_wait_and_wakes_readers() {
    // Regression test for CB-500: when an RwLock::write() waiter's `on_contention` callback
    // contends on a separate `sync::Mutex`, the outer write-wait edge must not be clobbered,
    // and when the writer times out, waiting readers must be notified promptly.
    let inner = Arc::new(Mutex::with_limits("cb500.inner", 0_u32, Duration::from_secs(2), Duration::from_millis(20)));
    let inner_cb = Arc::clone(&inner);
    let inner_holder_guard = inner.lock().unwrap();

    let rw = Arc::new(RwLock::with_limits("cb500.outer_rw", 42_u32, Duration::from_millis(10), Duration::from_millis(25)).with_contention_callback(
        move |_| {
            // Contends on `inner` (held by main thread) until `inner` times out.
            let _ = inner_cb.lock();
        },
    ));

    let (r_held_tx, r_held_rx) = mpsc::channel();
    let (r_release_tx, r_release_rx) = mpsc::channel();
    let rw_r1 = Arc::clone(&rw);
    let reader_holder = std::thread::spawn(move || {
        let _r = rw_r1.read().unwrap();
        r_held_tx.send(()).unwrap();
        r_release_rx.recv().unwrap();
    });
    r_held_rx.recv().unwrap();

    let rw_writer = Arc::clone(&rw);
    let writer = std::thread::spawn(move || rw_writer.write().map(|g| *g));

    // Wait for the writer to time out while `inner` is also contended inside `on_contention`.
    let write_res = writer.join().unwrap();
    assert!(matches!(write_res, Err(LockError::TimedOut { ref lock_name, .. }) if lock_name == "cb500.outer_rw"));

    // After the writer timed out and cancelled its wait, another reader must NOT see a stale
    // waiting writer and must acquire `read()` immediately while `reader_holder` still holds read.
    assert_eq!(*rw.try_read().unwrap(), 42);

    drop(inner_holder_guard);
    r_release_tx.send(()).unwrap();
    reader_holder.join().unwrap();
    assert_eq!(rw.core.waiter_count.load(Ordering::SeqCst), 0);
}

#[test]
fn concurrent_readers_debug_formatting_and_owned_access_work_cleanly() {
    let rw = Arc::new(RwLock::named("test.rw.concurrent", 123_u32));
    let r1 = rw.read().unwrap();
    let dbg_locked = format!("{rw:?}");
    assert!(dbg_locked.contains("test.rw.concurrent"));
    assert!(dbg_locked.contains("123"));

    let rw_bg = Arc::clone(&rw);
    let r2_val = std::thread::spawn(move || *rw_bg.read().unwrap()).join().unwrap();
    assert_eq!(r2_val, 123);
    drop(r1);

    let mut mu = Mutex::from(String::from("hello"));
    {
        let _g = mu.lock().unwrap();
        let dbg_mu = format!("{mu:?}");
        assert!(dbg_mu.contains("<locked>"));
    }
    mu.get_mut().unwrap().push_str(" world");
    assert_eq!(mu.into_inner().unwrap(), "hello world");

    let err_deadlock = LockError::WouldDeadlock { lock_name: String::from("a"), cycle: vec![String::from("t1 -> a"), String::from("a -> t1")] };
    assert!(err_deadlock.to_string().contains("t1 -> a -> a -> t1"));
    let err_timeout = LockError::TimedOut { lock_name: String::from("b"), wait_ms: 42 };
    assert!(err_timeout.to_string().contains("42ms"));
    let err_poison = LockError::Poisoned { lock_name: String::from("c") };
    assert!(err_poison.to_string().contains("poisoned"));
    assert!(TryLockError::WouldBlock.to_string().contains("another thread"));
}

#[test]
fn keyed_lock_table_evicts_shrinks_and_supports_nested_distinct_keys() {
    let table = Arc::new(KeyedLockTable::new("test.keyed"));
    let mut key_a = [0_u8; 32];
    key_a[0] = 1;
    let mut key_b = [0_u8; 32];
    key_b[0] = 2;

    // Distinct keys (e.g. parent dir + child file) never alias or self-deadlock.
    {
        let _ga = table.lock_with_timeout(key_a, Duration::from_secs(1)).unwrap();
        let _gb = table.lock_with_timeout(key_b, Duration::from_secs(1)).unwrap();
        assert_eq!(table.active_len(), 2);
        // Same-thread re-entry on same key returns WouldDeadlock immediately.
        assert!(matches!(table.lock_with_timeout(key_a, Duration::from_secs(1)), Err(LockError::WouldDeadlock { .. })));
    }
    assert_eq!(table.active_len(), 0);

    // Concurrent contention on same key honors timeout and wakes promptly on release.
    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let t_bg = Arc::clone(&table);
    let holder = std::thread::spawn(move || {
        let _g = t_bg.lock_with_timeout(key_a, Duration::from_secs(1)).unwrap();
        locked_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    locked_rx.recv().unwrap();
    assert!(matches!(table.lock_with_timeout(key_a, Duration::from_millis(25)), Err(LockError::TimedOut { .. })));
    release_tx.send(()).unwrap();
    let _reacquired = table.lock_with_timeout(key_a, Duration::from_secs(2)).unwrap();
    holder.join().unwrap();
    drop(_reacquired);

    // Holding many distinct keys concurrently and releasing all shrinks capacity back when idle.
    {
        let mut guards = Vec::new();
        for i in 0_u32..160 {
            let mut k = [0_u8; 32];
            k[..4].copy_from_slice(&i.to_le_bytes());
            guards.push(table.lock_with_timeout(k, Duration::from_secs(1)).unwrap());
        }
        assert_eq!(table.active_len(), 160);
        assert!(table.capacity() >= 160);
    }
    assert_eq!(table.active_len(), 0);
    assert_eq!(table.capacity(), 0, "idle KeyedLockTable must shrink back to 0");
}

#[test]
fn parallel_rwlock_readers_and_uncontended_fast_path_preserve_cycle_detection() {
    let rw = Arc::new(RwLock::named("test.parallel.readers", 42_u64));
    let reader_count = 4;
    let barrier = Arc::new(Barrier::new(reader_count));
    let handles: Vec<_> = (0..reader_count)
        .map(|_| {
            let rw = Arc::clone(&rw);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                // All readers hold the shared lock simultaneously across the barrier.
                let guard = rw.read().unwrap();
                assert_eq!(*guard, 42);
                barrier.wait();
                drop(guard);

                // Repeated uncontended read / try_read cycles succeed without contention.
                for _ in 0..256 {
                    let g = rw.try_read().unwrap();
                    assert_eq!(*g, 42);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(rw.contention_reports(), 0);

    // After uncontended fast-path usage, self-reentry and writer acquisition still work cleanly.
    {
        let mut w = rw.write().unwrap();
        *w = 99;
        assert!(matches!(rw.try_read(), Err(TryLockError::WouldDeadlock { .. })));
    }
    assert_eq!(*rw.read().unwrap(), 99);
}
