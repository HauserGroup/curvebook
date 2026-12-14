//! Checked shared-state locks with same-thread re-entry detection, multi-thread wait-for cycle
//! detection, contention reporting, and bounded waits.
//!
//! All production and test shared-state locks across CurveBook use [`Mutex`] and [`RwLock`] rather
//! than raw `std::sync` primitives so re-entrant lock bugs, AB/BA cycles, and wedged holders
//! surface as typed [`LockError`] values instead of hanging or panicking.
//!
//! Tracks per-thread active holders and wait edges in an internal lock graph, wakes waiters via
//! `Condvar::wait_timeout`, reports non-long-job holders that keep waiters past `warn_limit`, and
//! returns [`LockError::TimedOut`] at `wait_timeout` unless an active holder used
//! [`Mutex::lock_long_job`], [`RwLock::read_long_job`], or [`RwLock::write_long_job`].

mod graph;
#[cfg(test)]
mod tests;

use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

/// Default wait duration before a non-long-job holder triggers a contention report (`2 s`).
pub const DEFAULT_LOCK_WARN_LIMIT: Duration = Duration::from_secs(2);

/// Default wait duration before a waiter gives up on a non-long-job holder (`10 s`).
pub const DEFAULT_LOCK_WAIT_TIMEOUT: Duration = Duration::from_secs(10);

static NEXT_LOCK_ID: AtomicU64 = AtomicU64::new(1);
static TOTAL_CONTENTION_REPORTS: AtomicU64 = AtomicU64::new(0);

/// Return the process-wide count of lock contention reports emitted since startup.
#[must_use]
pub fn total_contention_reports() -> u64 {
    TOTAL_CONTENTION_REPORTS.load(Ordering::Relaxed)
}

/// Configurable warn and timeout durations enforced while waiting on a contended lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockLimits {
    /// Wait duration after which a non-long-job holder emits a contention report.
    pub warn_limit: Duration,
    /// Maximum wait duration before returning [`LockError::TimedOut`] for non-long-job holders.
    pub wait_timeout: Duration,
}

impl Default for LockLimits {
    fn default() -> Self {
        Self { warn_limit: DEFAULT_LOCK_WARN_LIMIT, wait_timeout: DEFAULT_LOCK_WAIT_TIMEOUT }
    }
}

impl LockLimits {
    /// Construct explicit warn and wait-timeout limits.
    #[must_use]
    pub const fn new(warn_limit: Duration, wait_timeout: Duration) -> Self {
        Self { warn_limit, wait_timeout }
    }
}

/// Diagnostic payload emitted once per wait when a non-long-job holder exceeds `warn_limit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentionReport {
    /// Human-readable label of the contended lock.
    pub lock_name: String,
    /// Elapsed wait time in milliseconds when the report was emitted.
    pub waited_ms: u64,
    /// Configured `warn_limit` in milliseconds.
    pub warn_limit_ms: u64,
    /// Label of the waiting thread.
    pub waiter_thread: String,
    /// Labels of threads currently holding the lock.
    pub holder_threads: Vec<String>,
}

impl fmt::Display for ContentionReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let holders = if self.holder_threads.is_empty() { String::from("unknown") } else { self.holder_threads.join(", ") };
        write!(
            f,
            "lock `{}` contended for {}ms (warn limit {}ms); waiter={} holders=[{}]",
            self.lock_name, self.waited_ms, self.warn_limit_ms, self.waiter_thread, holders
        )
    }
}

/// Structured error returned when acquiring a [`Mutex`] or [`RwLock`] fails cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    /// Acquiring the lock would self-reenter incompatibly or close a wait-for cycle.
    WouldDeadlock {
        /// Human-readable label identifying the target lock.
        lock_name: String,
        /// Ordered wait/hold edges forming the deadlock cycle.
        cycle: Vec<String>,
    },
    /// A non-long-job holder kept the lock beyond `wait_timeout`.
    TimedOut {
        /// Human-readable label identifying the target lock.
        lock_name: String,
        /// Total wait time in milliseconds before giving up.
        wait_ms: u64,
    },
    /// A previous writer panicked while holding the underlying synchronization primitive.
    Poisoned {
        /// Human-readable label identifying the poisoned lock.
        lock_name: String,
    },
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WouldDeadlock { lock_name, cycle } => {
                if cycle.is_empty() {
                    write!(f, "lock `{lock_name}` would deadlock")
                } else {
                    write!(f, "lock `{lock_name}` would deadlock: {}", cycle.join(" -> "))
                }
            }
            Self::TimedOut { lock_name, wait_ms } => {
                write!(f, "timed out waiting {wait_ms}ms for lock `{lock_name}`")
            }
            Self::Poisoned { lock_name } => {
                write!(f, "lock `{lock_name}` was poisoned by a panicking holder")
            }
        }
    }
}

impl std::error::Error for LockError {}

/// Structured error returned by non-blocking [`Mutex::try_lock`], [`RwLock::try_read`], and
/// [`RwLock::try_write`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TryLockError {
    /// Another thread currently holds an incompatible lock.
    WouldBlock,
    /// Acquiring the lock would self-reenter incompatibly on the current thread.
    WouldDeadlock {
        /// Human-readable label identifying the target lock.
        lock_name: String,
        /// Ordered description of the incompatible self-hold.
        cycle: Vec<String>,
    },
    /// A previous writer panicked while holding the underlying synchronization primitive.
    Poisoned {
        /// Human-readable label identifying the poisoned lock.
        lock_name: String,
    },
}

impl fmt::Display for TryLockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WouldBlock => f.write_str("lock is currently held by another thread"),
            Self::WouldDeadlock { lock_name, cycle } => {
                if cycle.is_empty() {
                    write!(f, "lock `{lock_name}` would deadlock")
                } else {
                    write!(f, "lock `{lock_name}` would deadlock: {}", cycle.join(" -> "))
                }
            }
            Self::Poisoned { lock_name } => {
                write!(f, "lock `{lock_name}` was poisoned by a panicking holder")
            }
        }
    }
}

impl std::error::Error for TryLockError {}

type ContentionCallback = Arc<dyn Fn(&ContentionReport) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct LockId(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum LockMode {
    Shared,
    Exclusive,
}

impl LockMode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Exclusive => "exclusive",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AcquireOptions {
    mode: LockMode,
    is_long_job: bool,
    recover_poison: bool,
}

enum RawTryResult<G> {
    Acquired(G),
    WouldBlock,
    Poisoned,
}

#[allow(clippy::disallowed_types)]
fn map_raw_try_result<G>(res: std::sync::TryLockResult<G>, recover_poison: bool) -> RawTryResult<G> {
    match res {
        Ok(guard) => RawTryResult::Acquired(guard),
        Err(std::sync::TryLockError::WouldBlock) => RawTryResult::WouldBlock,
        Err(std::sync::TryLockError::Poisoned(poisoned)) => {
            if recover_poison {
                RawTryResult::Acquired(poisoned.into_inner())
            } else {
                RawTryResult::Poisoned
            }
        }
    }
}

#[allow(clippy::disallowed_types)]
fn fmt_lock_debug<T: ?Sized + fmt::Debug, G: Deref<Target = T>>(
    f: &mut fmt::Formatter<'_>,
    type_name: &str,
    lock_name: &str,
    res: std::sync::TryLockResult<G>,
) -> fmt::Result {
    let mut d = f.debug_struct(type_name);
    d.field("name", &lock_name);
    match res {
        Ok(guard) => {
            d.field("data", &&*guard);
        }
        Err(std::sync::TryLockError::Poisoned(err)) => {
            d.field("data", &&**err.get_ref());
            d.field("poisoned", &true);
        }
        Err(std::sync::TryLockError::WouldBlock) => {
            d.field("data", &format_args!("<locked>"));
        }
    }
    d.finish_non_exhaustive()
}

#[derive(Debug)]
struct LockRegistrySlot {
    id: LockId,
    had_contention: AtomicBool,
}

impl Drop for LockRegistrySlot {
    fn drop(&mut self) {
        if self.had_contention.load(Ordering::Acquire) {
            graph::remove_lock(self.id);
        }
    }
}

struct SyncCore {
    slot: LockRegistrySlot,
    name: String,
    limits: LockLimits,
    contention_reports: AtomicU64,
    on_contention: Option<ContentionCallback>,
    waiter_count: AtomicUsize,
    waiting_writers: AtomicUsize,
    #[allow(clippy::disallowed_types)]
    wait_mu: std::sync::Mutex<u64>,
    wait_cv: std::sync::Condvar,
}

impl SyncCore {
    fn new(name: String, limits: LockLimits) -> Self {
        let id = LockId(NEXT_LOCK_ID.fetch_add(1, Ordering::Relaxed));
        Self {
            slot: LockRegistrySlot { id, had_contention: AtomicBool::new(false) },
            name,
            limits,
            contention_reports: AtomicU64::new(0),
            on_contention: None,
            waiter_count: AtomicUsize::new(0),
            waiting_writers: AtomicUsize::new(0),
            wait_mu: {
                #[allow(clippy::disallowed_types)]
                std::sync::Mutex::new(0)
            },
            wait_cv: std::sync::Condvar::new(),
        }
    }

    fn wait_seq(&self) -> u64 {
        let guard = self.wait_mu.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard
    }

    fn bump_seq_and_notify_all(&self) {
        let mut guard = self.wait_mu.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = guard.wrapping_add(1);
        drop(guard);
        self.wait_cv.notify_all();
    }

    fn wait_for_seq_change(&self, observed_seq: u64, timeout: Duration) {
        let mut guard = self.wait_mu.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *guard != observed_seq {
            return;
        }
        let (next_guard, _wait_res) = self.wait_cv.wait_timeout(guard, timeout).unwrap_or_else(std::sync::PoisonError::into_inner);
        guard = next_guard;
        let _ = *guard;
    }

    fn emit_contention_report(&self, waited: Duration, waiter_thread: &str, holder_threads: Vec<String>) {
        self.contention_reports.fetch_add(1, Ordering::Relaxed);
        TOTAL_CONTENTION_REPORTS.fetch_add(1, Ordering::Relaxed);
        let report = ContentionReport {
            lock_name: self.name.clone(),
            waited_ms: duration_to_ms_u64(waited),
            warn_limit_ms: duration_to_ms_u64(self.limits.warn_limit),
            waiter_thread: waiter_thread.to_owned(),
            holder_threads,
        };
        if let Some(callback) = &self.on_contention {
            callback(&report);
        } else {
            eprintln!("[curvebook-sync] {report}");
        }
    }

    fn release_hold(&self, is_long_job: bool) {
        graph::release_hold(self.slot.id, is_long_job);
        if self.waiter_count.load(Ordering::SeqCst) > 0 {
            graph::bump_edge_gen();
            self.bump_seq_and_notify_all();
        }
    }
}

struct GuardReleaseToken<'a> {
    core: &'a SyncCore,
    is_long_job: bool,
}

impl Drop for GuardReleaseToken<'_> {
    fn drop(&mut self) {
        self.core.release_hold(self.is_long_job);
    }
}

/// Mutual-exclusion lock checking same-thread re-entry, multi-thread cycles, and wait budgets.
pub struct Mutex<T: ?Sized> {
    core: SyncCore,
    #[allow(clippy::disallowed_types)]
    inner: std::sync::Mutex<T>,
}

impl<T> Mutex<T> {
    /// Create a new [`Mutex`] using the wrapped type name as its diagnostic lock name.
    #[must_use]
    pub fn new(value: T) -> Self {
        Self::named(core::any::type_name::<T>(), value)
    }

    /// Create a new [`Mutex`] with an explicit diagnostic `name` and default limits.
    #[must_use]
    pub fn named(name: impl Into<String>, value: T) -> Self {
        Self::with_limits(name, value, DEFAULT_LOCK_WARN_LIMIT, DEFAULT_LOCK_WAIT_TIMEOUT)
    }

    /// Create a new [`Mutex`] with explicit `warn_limit` and `wait_timeout` bounds.
    #[must_use]
    pub fn with_limits(name: impl Into<String>, value: T, warn_limit: Duration, wait_timeout: Duration) -> Self {
        Self {
            core: SyncCore::new(name.into(), LockLimits::new(warn_limit, wait_timeout)),
            inner: {
                #[allow(clippy::disallowed_types)]
                std::sync::Mutex::new(value)
            },
        }
    }

    /// Install a callback invoked once per wait when a non-long-job holder exceeds `warn_limit`.
    #[must_use]
    pub fn with_contention_callback(mut self, callback: impl Fn(&ContentionReport) + Send + Sync + 'static) -> Self {
        self.core.on_contention = Some(Arc::new(callback));
        self
    }

    /// Consume the mutex and return its inner value, or [`LockError::Poisoned`] if poisoned.
    ///
    /// # Errors
    /// Returns [`LockError::Poisoned`] if a panicking thread poisoned the underlying mutex.
    pub fn into_inner(self) -> Result<T, LockError> {
        let lock_name = self.core.name.clone();
        self.inner.into_inner().map_err(|_| LockError::Poisoned { lock_name })
    }
}

impl<T: ?Sized> Mutex<T> {
    /// Diagnostic name assigned to this lock.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.core.name
    }

    /// Configured warn and wait-timeout limits for this lock.
    #[must_use]
    pub const fn limits(&self) -> LockLimits {
        self.core.limits
    }

    /// Number of contention reports emitted for this lock instance.
    #[must_use]
    pub fn contention_reports(&self) -> u64 {
        self.core.contention_reports.load(Ordering::Relaxed)
    }

    /// Return `true` if a panicking holder poisoned this mutex.
    #[must_use]
    pub fn is_poisoned(&self) -> bool {
        self.inner.is_poisoned()
    }

    /// Clear the poison state so subsequent normal acquisitions succeed again.
    pub fn clear_poison(&self) {
        self.inner.clear_poison();
    }

    /// Acquire the mutex, checking for re-entry, wait-for cycles, poisoning, and wait timeout.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`], [`LockError::TimedOut`], or [`LockError::Poisoned`].
    pub fn lock(&self) -> Result<MutexGuard<'_, T>, LockError> {
        self.acquire_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: false, recover_poison: false })
    }

    /// Acquire the mutex labelled as an intentional long job so waiters wait past normal limits.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`], [`LockError::TimedOut`], or [`LockError::Poisoned`].
    pub fn lock_long_job(&self) -> Result<MutexGuard<'_, T>, LockError> {
        self.acquire_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: true, recover_poison: false })
    }

    /// Acquire the mutex, recovering inner state if a prior holder panicked while still checking
    /// for deadlocks and timeouts.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`] or [`LockError::TimedOut`].
    pub fn lock_or_recover(&self) -> Result<MutexGuard<'_, T>, LockError> {
        self.acquire_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: false, recover_poison: true })
    }

    /// Acquire the mutex as a labelled long job, recovering inner state if poisoned.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`] or [`LockError::TimedOut`].
    pub fn lock_long_job_or_recover(&self) -> Result<MutexGuard<'_, T>, LockError> {
        self.acquire_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: true, recover_poison: true })
    }

    /// Attempt to acquire the mutex without blocking.
    ///
    /// # Errors
    /// Returns [`TryLockError::WouldBlock`], [`TryLockError::WouldDeadlock`], or
    /// [`TryLockError::Poisoned`].
    pub fn try_lock(&self) -> Result<MutexGuard<'_, T>, TryLockError> {
        self.try_acquire_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: false, recover_poison: false })
    }

    /// Attempt to acquire the mutex without blocking, recovering poisoned inner state.
    ///
    /// # Errors
    /// Returns [`TryLockError::WouldBlock`] or [`TryLockError::WouldDeadlock`].
    pub fn try_lock_or_recover(&self) -> Result<MutexGuard<'_, T>, TryLockError> {
        self.try_acquire_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: false, recover_poison: true })
    }

    /// Borrow the protected data mutably when the caller holds `&mut Mutex<T>`.
    ///
    /// # Errors
    /// Returns [`LockError::Poisoned`] if the underlying mutex is poisoned.
    pub fn get_mut(&mut self) -> Result<&mut T, LockError> {
        let lock_name = self.core.name.clone();
        self.inner.get_mut().map_err(|_| LockError::Poisoned { lock_name })
    }

    fn acquire_with(&self, opts: AcquireOptions) -> Result<MutexGuard<'_, T>, LockError> {
        let guard = graph::acquire(&self.core, opts, || map_raw_try_result(self.inner.try_lock(), opts.recover_poison))?;
        Ok(MutexGuard { guard, _release: GuardReleaseToken { core: &self.core, is_long_job: opts.is_long_job } })
    }

    fn try_acquire_with(&self, opts: AcquireOptions) -> Result<MutexGuard<'_, T>, TryLockError> {
        let guard = graph::try_acquire(&self.core, opts, || map_raw_try_result(self.inner.try_lock(), opts.recover_poison))?;
        Ok(MutexGuard { guard, _release: GuardReleaseToken { core: &self.core, is_long_job: opts.is_long_job } })
    }
}

impl<T: Default> Default for Mutex<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> From<T> for Mutex<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for Mutex<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_lock_debug(f, "Mutex", &self.core.name, self.inner.try_lock())
    }
}

/// RAII exclusive guard returned by [`Mutex`] acquisition methods.
pub struct MutexGuard<'a, T: ?Sized> {
    // Field order is load-bearing: `guard` drops first to unlock the OS mutex before `_release`
    // clears the lock graph and notifies waiting threads.
    #[allow(clippy::disallowed_types)]
    guard: std::sync::MutexGuard<'a, T>,
    _release: GuardReleaseToken<'a>,
}

impl<T: ?Sized> Deref for MutexGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl<T: ?Sized> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.guard
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for MutexGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: ?Sized + fmt::Display> fmt::Display for MutexGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

/// Reader-writer lock checking same-thread re-entry, multi-thread cycles, and wait budgets.
pub struct RwLock<T: ?Sized> {
    core: SyncCore,
    #[allow(clippy::disallowed_types)]
    inner: std::sync::RwLock<T>,
}

impl<T> RwLock<T> {
    /// Create a new [`RwLock`] using the wrapped type name as its diagnostic lock name.
    #[must_use]
    pub fn new(value: T) -> Self {
        Self::named(core::any::type_name::<T>(), value)
    }

    /// Create a new [`RwLock`] with an explicit diagnostic `name` and default limits.
    #[must_use]
    pub fn named(name: impl Into<String>, value: T) -> Self {
        Self::with_limits(name, value, DEFAULT_LOCK_WARN_LIMIT, DEFAULT_LOCK_WAIT_TIMEOUT)
    }

    /// Create a new [`RwLock`] with explicit `warn_limit` and `wait_timeout` bounds.
    #[must_use]
    pub fn with_limits(name: impl Into<String>, value: T, warn_limit: Duration, wait_timeout: Duration) -> Self {
        Self {
            core: SyncCore::new(name.into(), LockLimits::new(warn_limit, wait_timeout)),
            inner: {
                #[allow(clippy::disallowed_types)]
                std::sync::RwLock::new(value)
            },
        }
    }

    /// Install a callback invoked once per wait when a non-long-job holder exceeds `warn_limit`.
    #[must_use]
    pub fn with_contention_callback(mut self, callback: impl Fn(&ContentionReport) + Send + Sync + 'static) -> Self {
        self.core.on_contention = Some(Arc::new(callback));
        self
    }

    /// Consume the lock and return its inner value, or [`LockError::Poisoned`] if poisoned.
    ///
    /// # Errors
    /// Returns [`LockError::Poisoned`] if a panicking writer poisoned the underlying lock.
    pub fn into_inner(self) -> Result<T, LockError> {
        let lock_name = self.core.name.clone();
        self.inner.into_inner().map_err(|_| LockError::Poisoned { lock_name })
    }
}

impl<T: ?Sized> RwLock<T> {
    /// Diagnostic name assigned to this lock.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.core.name
    }

    /// Configured warn and wait-timeout limits for this lock.
    #[must_use]
    pub const fn limits(&self) -> LockLimits {
        self.core.limits
    }

    /// Number of contention reports emitted for this lock instance.
    #[must_use]
    pub fn contention_reports(&self) -> u64 {
        self.core.contention_reports.load(Ordering::Relaxed)
    }

    /// Return `true` if a panicking writer poisoned this lock.
    #[must_use]
    pub fn is_poisoned(&self) -> bool {
        self.inner.is_poisoned()
    }

    /// Clear the poison state so subsequent normal acquisitions succeed again.
    pub fn clear_poison(&self) {
        self.inner.clear_poison();
    }

    /// Acquire shared read access, checking for re-entry, cycles, poisoning, and wait timeout.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`], [`LockError::TimedOut`], or [`LockError::Poisoned`].
    pub fn read(&self) -> Result<RwLockReadGuard<'_, T>, LockError> {
        self.acquire_read_with(AcquireOptions { mode: LockMode::Shared, is_long_job: false, recover_poison: false })
    }

    /// Acquire shared read access labelled as an intentional long job.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`], [`LockError::TimedOut`], or [`LockError::Poisoned`].
    pub fn read_long_job(&self) -> Result<RwLockReadGuard<'_, T>, LockError> {
        self.acquire_read_with(AcquireOptions { mode: LockMode::Shared, is_long_job: true, recover_poison: false })
    }

    /// Acquire shared read access, recovering inner state if poisoned.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`] or [`LockError::TimedOut`].
    pub fn read_or_recover(&self) -> Result<RwLockReadGuard<'_, T>, LockError> {
        self.acquire_read_with(AcquireOptions { mode: LockMode::Shared, is_long_job: false, recover_poison: true })
    }

    /// Acquire shared read access as a labelled long job, recovering inner state if poisoned.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`] or [`LockError::TimedOut`].
    pub fn read_long_job_or_recover(&self) -> Result<RwLockReadGuard<'_, T>, LockError> {
        self.acquire_read_with(AcquireOptions { mode: LockMode::Shared, is_long_job: true, recover_poison: true })
    }

    /// Acquire exclusive write access, checking for re-entry, cycles, poisoning, and wait timeout.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`], [`LockError::TimedOut`], or [`LockError::Poisoned`].
    pub fn write(&self) -> Result<RwLockWriteGuard<'_, T>, LockError> {
        self.acquire_write_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: false, recover_poison: false })
    }

    /// Acquire exclusive write access labelled as an intentional long job.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`], [`LockError::TimedOut`], or [`LockError::Poisoned`].
    pub fn write_long_job(&self) -> Result<RwLockWriteGuard<'_, T>, LockError> {
        self.acquire_write_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: true, recover_poison: false })
    }

    /// Acquire exclusive write access, recovering inner state if poisoned.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`] or [`LockError::TimedOut`].
    pub fn write_or_recover(&self) -> Result<RwLockWriteGuard<'_, T>, LockError> {
        self.acquire_write_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: false, recover_poison: true })
    }

    /// Acquire exclusive write access as a labelled long job, recovering inner state if poisoned.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`] or [`LockError::TimedOut`].
    pub fn write_long_job_or_recover(&self) -> Result<RwLockWriteGuard<'_, T>, LockError> {
        self.acquire_write_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: true, recover_poison: true })
    }

    /// Attempt to acquire shared read access without blocking.
    ///
    /// # Errors
    /// Returns [`TryLockError::WouldBlock`], [`TryLockError::WouldDeadlock`], or
    /// [`TryLockError::Poisoned`].
    pub fn try_read(&self) -> Result<RwLockReadGuard<'_, T>, TryLockError> {
        self.try_acquire_read_with(AcquireOptions { mode: LockMode::Shared, is_long_job: false, recover_poison: false })
    }

    /// Attempt to acquire shared read access without blocking, recovering poisoned state.
    ///
    /// # Errors
    /// Returns [`TryLockError::WouldBlock`] or [`TryLockError::WouldDeadlock`].
    pub fn try_read_or_recover(&self) -> Result<RwLockReadGuard<'_, T>, TryLockError> {
        self.try_acquire_read_with(AcquireOptions { mode: LockMode::Shared, is_long_job: false, recover_poison: true })
    }

    /// Attempt to acquire exclusive write access without blocking.
    ///
    /// # Errors
    /// Returns [`TryLockError::WouldBlock`], [`TryLockError::WouldDeadlock`], or
    /// [`TryLockError::Poisoned`].
    pub fn try_write(&self) -> Result<RwLockWriteGuard<'_, T>, TryLockError> {
        self.try_acquire_write_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: false, recover_poison: false })
    }

    /// Attempt to acquire exclusive write access without blocking, recovering poisoned state.
    ///
    /// # Errors
    /// Returns [`TryLockError::WouldBlock`] or [`TryLockError::WouldDeadlock`].
    pub fn try_write_or_recover(&self) -> Result<RwLockWriteGuard<'_, T>, TryLockError> {
        self.try_acquire_write_with(AcquireOptions { mode: LockMode::Exclusive, is_long_job: false, recover_poison: true })
    }

    /// Borrow the protected data mutably when the caller holds `&mut RwLock<T>`.
    ///
    /// # Errors
    /// Returns [`LockError::Poisoned`] if the underlying lock is poisoned.
    pub fn get_mut(&mut self) -> Result<&mut T, LockError> {
        let lock_name = self.core.name.clone();
        self.inner.get_mut().map_err(|_| LockError::Poisoned { lock_name })
    }

    fn acquire_read_with(&self, opts: AcquireOptions) -> Result<RwLockReadGuard<'_, T>, LockError> {
        let guard = graph::acquire(&self.core, opts, || map_raw_try_result(self.inner.try_read(), opts.recover_poison))?;
        Ok(RwLockReadGuard { guard, _release: GuardReleaseToken { core: &self.core, is_long_job: opts.is_long_job } })
    }

    fn acquire_write_with(&self, opts: AcquireOptions) -> Result<RwLockWriteGuard<'_, T>, LockError> {
        let guard = graph::acquire(&self.core, opts, || map_raw_try_result(self.inner.try_write(), opts.recover_poison))?;
        Ok(RwLockWriteGuard { guard, _release: GuardReleaseToken { core: &self.core, is_long_job: opts.is_long_job } })
    }

    fn try_acquire_read_with(&self, opts: AcquireOptions) -> Result<RwLockReadGuard<'_, T>, TryLockError> {
        let guard = graph::try_acquire(&self.core, opts, || map_raw_try_result(self.inner.try_read(), opts.recover_poison))?;
        Ok(RwLockReadGuard { guard, _release: GuardReleaseToken { core: &self.core, is_long_job: opts.is_long_job } })
    }

    fn try_acquire_write_with(&self, opts: AcquireOptions) -> Result<RwLockWriteGuard<'_, T>, TryLockError> {
        let guard = graph::try_acquire(&self.core, opts, || map_raw_try_result(self.inner.try_write(), opts.recover_poison))?;
        Ok(RwLockWriteGuard { guard, _release: GuardReleaseToken { core: &self.core, is_long_job: opts.is_long_job } })
    }
}

impl<T: Default> Default for RwLock<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> From<T> for RwLock<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for RwLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_lock_debug(f, "RwLock", &self.core.name, self.inner.try_read())
    }
}

/// RAII shared read guard returned by [`RwLock`] read methods.
pub struct RwLockReadGuard<'a, T: ?Sized> {
    // Field order is load-bearing: `guard` drops before `_release` (see `MutexGuard`).
    #[allow(clippy::disallowed_types)]
    guard: std::sync::RwLockReadGuard<'a, T>,
    _release: GuardReleaseToken<'a>,
}

impl<T: ?Sized> Deref for RwLockReadGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for RwLockReadGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: ?Sized + fmt::Display> fmt::Display for RwLockReadGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

/// RAII exclusive write guard returned by [`RwLock`] write methods.
pub struct RwLockWriteGuard<'a, T: ?Sized> {
    // Field order is load-bearing: `guard` drops before `_release` (see `MutexGuard`).
    #[allow(clippy::disallowed_types)]
    guard: std::sync::RwLockWriteGuard<'a, T>,
    _release: GuardReleaseToken<'a>,
}

impl<T: ?Sized> Deref for RwLockWriteGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl<T: ?Sized> DerefMut for RwLockWriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.guard
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for RwLockWriteGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: ?Sized + fmt::Display> fmt::Display for RwLockWriteGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&**self, f)
    }
}

fn duration_to_ms_u64(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

const KEYED_LOCK_IDLE_SHRINK_CAPACITY: usize = 64;

/// Per-key mutual exclusion table backed by a live active-key table and [`std::sync::Condvar`].
///
/// Entries exist only while a key is held and table capacity shrinks back when idle (`CB-307`),
/// avoiding unbounded `Box::leak` allocations without introducing fixed-size stripe aliasing
/// (so holding a lock on a parent directory while acquiring locks on child files never
/// self-deadlocks).
#[derive(Debug)]
pub(crate) struct KeyedLockTable {
    name: &'static str,
    #[allow(clippy::disallowed_types)]
    held: std::sync::Mutex<std::collections::HashMap<[u8; 32], std::thread::ThreadId>>,
    cv: std::sync::Condvar,
}

impl KeyedLockTable {
    /// Construct an empty [`KeyedLockTable`] with diagnostic `name`.
    #[must_use]
    pub(crate) fn new(name: &'static str) -> Self {
        Self {
            name,
            held: {
                #[allow(clippy::disallowed_types)]
                std::sync::Mutex::new(std::collections::HashMap::new())
            },
            cv: std::sync::Condvar::new(),
        }
    }

    /// Acquire exclusive ownership of `key`, waiting up to `timeout` if held by another thread.
    ///
    /// # Errors
    /// Returns [`LockError::WouldDeadlock`] if the current thread already holds `key`, or
    /// [`LockError::TimedOut`] if another thread holds `key` past `timeout`.
    pub(crate) fn lock_with_timeout(&self, key: [u8; 32], timeout: Duration) -> Result<KeyedLockGuard<'_>, LockError> {
        let current_tid = std::thread::current().id();
        let started = std::time::Instant::now();
        let deadline = started.checked_add(timeout);
        let mut held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            match held.get(&key) {
                None => {
                    held.insert(key, current_tid);
                    return Ok(KeyedLockGuard { table: self, key });
                }
                Some(&holder_tid) if holder_tid == current_tid => {
                    return Err(LockError::WouldDeadlock {
                        lock_name: self.name.to_owned(),
                        cycle: vec![format!("{current_tid:?} already holds keyed lock `{}`", self.name)],
                    });
                }
                Some(_) => {}
            }
            let remaining = match deadline {
                Some(end) => end.saturating_duration_since(std::time::Instant::now()),
                None => timeout,
            };
            if remaining.is_zero() {
                return Err(LockError::TimedOut { lock_name: self.name.to_owned(), wait_ms: duration_to_ms_u64(started.elapsed().max(timeout)) });
            }
            let (next_held, wait_res) = self.cv.wait_timeout(held, remaining).unwrap_or_else(std::sync::PoisonError::into_inner);
            held = next_held;
            if wait_res.timed_out() && held.contains_key(&key) {
                return Err(LockError::TimedOut { lock_name: self.name.to_owned(), wait_ms: duration_to_ms_u64(started.elapsed()) });
            }
        }
    }

    /// Number of keys currently locked (diagnostic/test inspection helper).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_len(&self) -> usize {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// Current allocated hash table capacity (diagnostic/test inspection helper).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn capacity(&self) -> usize {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).capacity()
    }
}

/// RAII guard releasing a key acquired from [`KeyedLockTable`].
#[derive(Debug)]
pub(crate) struct KeyedLockGuard<'a> {
    table: &'a KeyedLockTable,
    key: [u8; 32],
}

impl Drop for KeyedLockGuard<'_> {
    fn drop(&mut self) {
        let mut held = self.table.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = held.remove(&self.key);
        if held.is_empty() && held.capacity() > KEYED_LOCK_IDLE_SHRINK_CAPACITY {
            held.shrink_to_fit();
        }
        drop(held);
        self.table.cv.notify_all();
    }
}
