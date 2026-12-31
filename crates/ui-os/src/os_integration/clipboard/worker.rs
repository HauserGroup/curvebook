//! Dedicated background clipboard worker for desktop pasteboard operations (`CB-1976`).
//!
//! External clipboard helpers (`wl-paste`/`xclip`/`xsel` on Linux/BSD, `pbcopy`/`pbpaste`/
//! `osascript` on macOS, `powershell`/`clip` on Windows) can stall when a clipboard owner hangs or
//! the OS pasteboard service is slow. This module offloads live clipboard subprocess calls to a
//! single named background worker thread (`cb-clipboard`) with:
//!
//! - Bounded UI-thread waits (`2 s` for text operations, `10 s` for binary figure/image/PDF ops).
//! - Immediate fast-fail while a previously timed-out clipboard operation is still draining on the
//!   worker thread, preventing unbounded request queuing.
//! - Exponential backoff (`1 s -> 60 s`) after timeouts or worker disconnects, logging once when
//!   the clipboard backend degrades and once when it recovers.

use std::fmt;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use curvebook_platform::sync::Mutex;

/// Maximum time the UI thread waits for a text clipboard read or write.
pub(super) const TEXT_OP_TIMEOUT: Duration = Duration::from_secs(2);

/// Maximum time the UI thread waits for a binary (PNG/PDF/SVG/EMF bundle or image) clipboard op.
pub(super) const BINARY_OP_TIMEOUT: Duration = Duration::from_secs(10);

/// Initial exponential backoff after a clipboard timeout or worker error.
pub(super) const INITIAL_BACKOFF: Duration = Duration::from_secs(1);

/// Maximum exponential backoff cap.
pub(super) const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// Maximum time [`shutdown_clipboard_worker`] waits for an active clipboard job to drain and join.
pub(super) const SHUTDOWN_JOIN_WAIT: Duration = Duration::from_secs(2);

type WorkerJob = Box<dyn FnOnce() + Send + 'static>;
type LogHook = Arc<dyn Fn(&str) + Send + Sync>;

/// Typed failure returned when the clipboard worker cannot service a request within its budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WorkerError {
    /// A previously timed-out clipboard operation is still draining on the worker thread.
    Busy,
    /// Clipboard backend recently timed out and is cooling down before retrying.
    Backoff { remaining: Duration },
    /// The UI-thread wait exceeded `timeout`; the worker continues draining in the background.
    TimedOut { timeout: Duration },
    /// The background worker thread could not be started or exited unexpectedly.
    Disconnected,
}

impl fmt::Display for WorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("clipboard worker is still draining a stalled clipboard owner"),
            Self::Backoff { remaining } => {
                write!(f, "clipboard backend cooling down for {}ms after previous timeout", remaining.as_millis())
            }
            Self::TimedOut { timeout } => {
                write!(f, "clipboard operation timed out after {}ms", timeout.as_millis())
            }
            Self::Disconnected => f.write_str("clipboard worker thread is unavailable"),
        }
    }
}

/// Pure exponential backoff schedule (`initial * 2^(failures - 1)`, capped at `max`).
#[must_use]
pub(super) fn backoff_duration(consecutive_failures: u32, initial: Duration, max: Duration) -> Duration {
    if consecutive_failures == 0 {
        return Duration::ZERO;
    }
    let shift = consecutive_failures.saturating_sub(1).min(16);
    let factor = 1_u32.checked_shl(shift).unwrap_or(u32::MAX);
    initial.saturating_mul(factor).min(max)
}

#[derive(Debug, Default)]
struct WorkerState {
    busy: bool,
    shut_down: bool,
    consecutive_failures: u32,
    backoff_until: Option<Instant>,
    logged_loss: bool,
}

pub(super) struct ClipboardWorker {
    tx: Mutex<Option<Sender<WorkerJob>>>,
    state: Arc<Mutex<WorkerState>>,
    done_rx: Mutex<Option<mpsc::Receiver<()>>>,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
    initial_backoff: Duration,
    max_backoff: Duration,
    log: LogHook,
}

impl ClipboardWorker {
    /// Spawn a new background clipboard worker with custom backoff bounds and log sink.
    pub(super) fn spawn_with(thread_name: &str, initial_backoff: Duration, max_backoff: Duration, log: LogHook) -> Result<Self, std::io::Error> {
        let (tx, rx) = mpsc::channel::<WorkerJob>();
        let (done_tx, done_rx) = mpsc::sync_channel::<()>(1);
        let join_handle = std::thread::Builder::new().name(thread_name.to_owned()).spawn(move || {
            let _done_guard = std::mem::DropGuard::new(done_tx, |signal| {
                let _ = signal.try_send(());
            });
            for job in rx {
                job();
            }
        })?;
        Ok(Self {
            tx: Mutex::named("ui.clipboard_worker.tx", Some(tx)),
            state: Arc::new(Mutex::named("ui.clipboard_worker.state", WorkerState::default())),
            done_rx: Mutex::named("ui.clipboard_worker.done", Some(done_rx)),
            join: Mutex::named("ui.clipboard_worker.join", Some(join_handle)),
            initial_backoff,
            max_backoff,
            log,
        })
    }

    /// Close the worker job channel and wait up to `max_wait` for the thread to exit and join so
    /// any active subprocess/staging-directory guards drop cleanly before process exit.
    ///
    /// Returns `true` if the worker thread exited and joined within `max_wait`.
    pub(super) fn shutdown(&self, max_wait: Duration) -> bool {
        if let Ok(mut guard) = self.state.lock() {
            guard.shut_down = true;
        }
        if let Ok(mut tx_guard) = self.tx.lock() {
            let _ = tx_guard.take();
        }
        let finished = if let Ok(done_guard) = self.done_rx.lock() {
            match done_guard.as_ref() {
                Some(rx) => match rx.recv_timeout(max_wait) {
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => true,
                    Err(RecvTimeoutError::Timeout) => false,
                },
                None => true,
            }
        } else {
            false
        };
        if finished {
            if let Ok(mut done_guard) = self.done_rx.lock() {
                let _ = done_guard.take();
            }
            let handle = self.join.lock().ok().and_then(|mut guard| guard.take());
            if let Some(join_handle) = handle
                && join_handle.thread().id() != std::thread::current().id()
            {
                let _ = join_handle.join();
            }
        }
        finished
    }

    /// Execute `job` on the background worker thread, waiting at most `timeout` on the calling thread.
    pub(super) fn execute<T, F>(&self, timeout: Duration, label: &str, job: F) -> Result<T, WorkerError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let now = Instant::now();
        {
            let mut guard = self.state.lock().map_err(|_| WorkerError::Disconnected)?;
            if guard.shut_down {
                return Err(WorkerError::Disconnected);
            }
            if guard.busy {
                return Err(WorkerError::Busy);
            }
            if let Some(until) = guard.backoff_until
                && now < until
            {
                return Err(WorkerError::Backoff { remaining: until.saturating_duration_since(now) });
            }
            guard.busy = true;
        }

        let (reply_tx, reply_rx) = mpsc::sync_channel::<T>(1);
        let state_for_worker = Arc::clone(&self.state);
        let wrapped: WorkerJob = Box::new(move || {
            let output = job();
            if let Ok(mut guard) = state_for_worker.lock() {
                guard.busy = false;
            }
            let _ = reply_tx.send(output);
        });

        let send_ok = self.tx.lock().ok().and_then(|guard| guard.as_ref().map(|tx| tx.send(wrapped).is_ok())).unwrap_or(false);
        if !send_ok {
            self.record_failure(label, true, "worker thread disconnected");
            return Err(WorkerError::Disconnected);
        }

        match reply_rx.recv_timeout(timeout) {
            Ok(value) => {
                self.record_success(label);
                Ok(value)
            }
            Err(RecvTimeoutError::Timeout) => {
                self.record_failure(label, false, &format!("timed out after {}ms", timeout.as_millis()));
                Err(WorkerError::TimedOut { timeout })
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.record_failure(label, true, "worker channel disconnected");
                Err(WorkerError::Disconnected)
            }
        }
    }

    fn record_success(&self, label: &str) {
        let recovered = if let Ok(mut guard) = self.state.lock() {
            guard.consecutive_failures = 0;
            guard.backoff_until = None;
            std::mem::replace(&mut guard.logged_loss, false)
        } else {
            false
        };
        if recovered {
            (self.log)(&format!("curvebook clipboard: backend recovered ({label})"));
        }
    }

    fn record_failure(&self, label: &str, clear_busy: bool, detail: &str) {
        let log_msg = if let Ok(mut guard) = self.state.lock() {
            if clear_busy {
                guard.busy = false;
            }
            guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
            let backoff = backoff_duration(guard.consecutive_failures, self.initial_backoff, self.max_backoff);
            guard.backoff_until = Some(Instant::now() + backoff);
            if !guard.logged_loss {
                guard.logged_loss = true;
                Some(format!("curvebook clipboard: {label} unavailable ({detail}); backing off for {}ms", backoff.as_millis()))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(msg) = log_msg {
            (self.log)(&msg);
        }
    }
}

static CLIPBOARD_WORKER: OnceLock<Option<ClipboardWorker>> = OnceLock::new();

fn global_worker() -> Option<&'static ClipboardWorker> {
    CLIPBOARD_WORKER
        .get_or_init(|| {
            let log: LogHook = Arc::new(|msg| eprintln!("{msg}"));
            ClipboardWorker::spawn_with("cb-clipboard", INITIAL_BACKOFF, MAX_BACKOFF, log).ok()
        })
        .as_ref()
}

/// Run a live OS clipboard job on the shared background worker with a bounded wait.
pub(super) fn run_on_clipboard_worker<T, F>(timeout: Duration, label: &str, job: F) -> Result<T, WorkerError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let Some(worker) = global_worker() else {
        return Err(WorkerError::Disconnected);
    };
    worker.execute(timeout, label, job)
}

/// Shut down the global clipboard worker thread if it has been spawned (never spawning it lazily).
pub(in crate::os_integration) fn shutdown_clipboard_worker() {
    if let Some(Some(worker)) = CLIPBOARD_WORKER.get() {
        let _ = worker.shutdown(SHUTDOWN_JOIN_WAIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    #[test]
    fn backoff_schedule_doubles_from_1s_to_60s_cap() {
        assert_eq!(backoff_duration(0, INITIAL_BACKOFF, MAX_BACKOFF), Duration::ZERO);
        assert_eq!(backoff_duration(1, INITIAL_BACKOFF, MAX_BACKOFF), Duration::from_secs(1));
        assert_eq!(backoff_duration(2, INITIAL_BACKOFF, MAX_BACKOFF), Duration::from_secs(2));
        assert_eq!(backoff_duration(3, INITIAL_BACKOFF, MAX_BACKOFF), Duration::from_secs(4));
        assert_eq!(backoff_duration(4, INITIAL_BACKOFF, MAX_BACKOFF), Duration::from_secs(8));
        assert_eq!(backoff_duration(5, INITIAL_BACKOFF, MAX_BACKOFF), Duration::from_secs(16));
        assert_eq!(backoff_duration(6, INITIAL_BACKOFF, MAX_BACKOFF), Duration::from_secs(32));
        assert_eq!(backoff_duration(7, INITIAL_BACKOFF, MAX_BACKOFF), Duration::from_secs(60));
        assert_eq!(backoff_duration(20, INITIAL_BACKOFF, MAX_BACKOFF), Duration::from_secs(60));
    }

    #[test]
    fn stalled_owner_times_out_fast_fails_while_busy_backs_off_and_recovers() -> Result<(), Box<dyn std::error::Error>> {
        let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::named("test.clipboard_worker.logs", Vec::new()));
        let logs_sink = Arc::clone(&logs);
        let worker = ClipboardWorker::spawn_with(
            "cb-clipboard-test",
            Duration::from_millis(80),
            Duration::from_millis(320),
            Arc::new(move |msg| {
                if let Ok(mut g) = logs_sink.lock() {
                    g.push(msg.to_owned());
                }
            }),
        )?;

        // 1. Stalled clipboard owner blocks until we release the barrier -> UI wait times out quickly.
        let release = Arc::new(Barrier::new(2));
        let release_worker = Arc::clone(&release);
        let err = worker.execute(Duration::from_millis(30), "read_text", move || {
            release_worker.wait();
            "stale"
        });
        assert_eq!(err, Err(WorkerError::TimedOut { timeout: Duration::from_millis(30) }));

        // 2. While the stalled owner is still draining, subsequent calls fast-fail immediately with Busy.
        let fast_fail = worker.execute(Duration::from_millis(30), "read_text", || "should-not-run");
        assert_eq!(fast_fail, Err(WorkerError::Busy));

        // 3. Release the stalled owner so the worker drains cleanly; backoff is still active.
        release.wait();
        // Wait briefly for the worker thread to clear `busy = false`.
        let wait_deadline = Instant::now() + Duration::from_millis(200);
        loop {
            match worker.execute(Duration::from_millis(30), "read_text", || "ok") {
                Err(WorkerError::Busy) if Instant::now() < wait_deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(WorkerError::Backoff { .. }) => break,
                other => return Err(format!("expected Backoff after stalled owner drained, got {other:?}").into()),
            }
        }

        // Loss must have been logged exactly once so far.
        let loss_count = logs.lock().map(|g| g.len()).unwrap_or(0);
        assert_eq!(loss_count, 1, "expected exactly one loss log before recovery");

        // 4. After backoff expires, a normal operation succeeds and logs recovery once.
        std::thread::sleep(Duration::from_millis(100));
        let recovered = worker.execute(Duration::from_millis(200), "read_text", || "fresh");
        assert_eq!(recovered, Ok("fresh"));

        // Second success does not log recovery again.
        assert_eq!(worker.execute(Duration::from_millis(200), "read_text", || "again"), Ok("again"));

        let recorded = logs.lock().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(recorded.len(), 2, "expected 1 loss log + 1 recovery log, got {recorded:?}");
        assert!(recorded.first().is_some_and(|m| m.contains("unavailable")));
        assert!(recorded.get(1).is_some_and(|m| m.contains("recovered")));
        assert!(worker.shutdown(Duration::from_secs(2)), "idle clipboard worker must shut down cleanly");
        Ok(())
    }

    #[test]
    fn shutdown_joins_active_job_cleanly_and_bounds_stalled_wait() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::{AtomicBool, Ordering};

        // 1. Active job drops its cleanup guard before `shutdown` returns.
        let worker = ClipboardWorker::spawn_with("cb-clipboard-shut-1", INITIAL_BACKOFF, MAX_BACKOFF, Arc::new(|_| {}))?;
        let started = Arc::new(Barrier::new(2));
        let started_bg = Arc::clone(&started);
        let guard_dropped = Arc::new(AtomicBool::new(false));
        let guard_dropped_bg = Arc::clone(&guard_dropped);
        let (tx, rx) = mpsc::channel();
        let _ = worker.execute(Duration::from_millis(20), "slow", move || {
            let _cleanup = std::mem::DropGuard::new(guard_dropped_bg, |flag| flag.store(true, Ordering::Release));
            started_bg.wait();
            let _ = rx.recv_timeout(Duration::from_secs(2));
        });
        started.wait();
        let _ = tx.send(());
        assert!(worker.shutdown(Duration::from_secs(2)), "worker must exit and join within bound");
        assert!(guard_dropped.load(Ordering::Acquire), "in-flight guard must drop before shutdown returns");
        assert_eq!(worker.execute(Duration::from_millis(50), "after_shutdown", || 1), Err(WorkerError::Disconnected));

        // 2. Permanently blocked job respects bounded shutdown wait, then joins once unblocked.
        let stalled = ClipboardWorker::spawn_with("cb-clipboard-shut-2", INITIAL_BACKOFF, MAX_BACKOFF, Arc::new(|_| {}))?;
        let gate = Arc::new(Barrier::new(2));
        let gate_bg = Arc::clone(&gate);
        let _ = stalled.execute(Duration::from_millis(10), "stalled", move || {
            gate_bg.wait();
        });
        let started_shut = Instant::now();
        assert!(!stalled.shutdown(Duration::from_millis(40)), "stalled worker must not block past max_wait");
        assert!(started_shut.elapsed() < Duration::from_secs(1), "shutdown must return promptly on timeout");
        gate.wait();
        assert!(stalled.shutdown(Duration::from_secs(2)), "worker must join once unblocked");
        Ok(())
    }
}
