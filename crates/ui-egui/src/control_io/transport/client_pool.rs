//! Concurrent pre-auth and authenticated control client admission pool and slot guards.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use super::limits::{MAX_AUTHENTICATED_CONTROL_CLIENTS, MAX_PRE_AUTH_CONTROL_CLIENTS};

struct PreAuthEntry {
    id: u64,
    evicted: Arc<AtomicBool>,
    evict_hook: Option<Box<dyn FnOnce() + Send>>,
}

struct ControlClientPoolInner {
    max_authenticated: usize,
    max_pre_auth: usize,
    max_live_pre_auth_threads: usize,
    next_id: AtomicU64,
    authenticated_count: AtomicUsize,
    live_pre_auth_threads: AtomicUsize,
    pre_auth_queue: curvebook_platform::sync::Mutex<VecDeque<PreAuthEntry>>,
}

/// Separate pre-auth (bounded FIFO eviction) and authenticated client pool manager for control servers.
#[derive(Clone)]
pub struct ControlClientPool {
    inner: Arc<ControlClientPoolInner>,
}

impl Default for ControlClientPool {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlClientPool {
    /// Create a pool with default limits ([`MAX_AUTHENTICATED_CONTROL_CLIENTS`] and [`MAX_PRE_AUTH_CONTROL_CLIENTS`]).
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(MAX_AUTHENTICATED_CONTROL_CLIENTS, MAX_PRE_AUTH_CONTROL_CLIENTS)
    }

    /// Create a pool with explicit authenticated and pre-auth caps.
    #[must_use]
    pub fn with_limits(max_authenticated: usize, max_pre_auth: usize) -> Self {
        Self {
            inner: Arc::new(ControlClientPoolInner {
                max_authenticated,
                max_pre_auth,
                max_live_pre_auth_threads: max_pre_auth.saturating_mul(2),
                next_id: AtomicU64::new(1),
                authenticated_count: AtomicUsize::new(0),
                live_pre_auth_threads: AtomicUsize::new(0),
                pre_auth_queue: curvebook_platform::sync::Mutex::named("control_client_pool.pre_auth", VecDeque::new()),
            }),
        }
    }

    /// Current number of active authenticated clients.
    #[must_use]
    pub fn authenticated_count(&self) -> usize {
        self.inner.authenticated_count.load(Ordering::Acquire)
    }

    /// Current number of active unauthenticated (pre-auth) clients.
    #[must_use]
    pub fn pre_auth_count(&self) -> usize {
        self.inner.pre_auth_queue.lock().map_or(0, |q| q.len())
    }

    /// Current number of live unauthenticated (pre-auth) client handler threads, including draining evicted slots.
    #[must_use]
    pub fn live_pre_auth_thread_count(&self) -> usize {
        self.inner.live_pre_auth_threads.load(Ordering::Acquire)
    }
}

/// Failure reason when admitting a new pre-auth control-plane client slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAdmissionError {
    /// Authenticated client pool is already at `max_authenticated`.
    AuthenticatedPoolFull,
    /// Pre-auth admission is disabled (`max_pre_auth == 0`).
    PreAuthDisabled,
    /// Live pre-auth handler threads (including draining evicted handlers) reached `max_live_pre_auth_threads`.
    LiveThreadCeilingReached,
    /// Internal pre-auth queue lock was poisoned.
    QueueLockPoisoned,
}

impl std::fmt::Display for ControlAdmissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AuthenticatedPoolFull => f.write_str("authenticated control client pool is full"),
            Self::PreAuthDisabled => f.write_str("pre-auth control client admission is disabled"),
            Self::LiveThreadCeilingReached => f.write_str("live pre-auth control client thread ceiling reached"),
            Self::QueueLockPoisoned => f.write_str("control client pre-auth queue lock poisoned"),
        }
    }
}

impl std::error::Error for ControlAdmissionError {}

impl ControlClientPool {
    /// Admit a new pre-auth client slot.
    ///
    /// Returns [`ControlAdmissionError`] when the authenticated pool is already at capacity,
    /// pre-auth admission is disabled, or live pre-auth client threads (including draining evicted
    /// handlers) have reached the ceiling. When the pre-auth pool is full and below the live thread
    /// ceiling, the oldest unauthenticated connection is evicted (its `evicted` flag is set and its
    /// `evict_hook` is invoked outside the lock) before admitting the new connection.
    ///
    /// # Errors
    /// Returns [`ControlAdmissionError`] when the pool cannot admit a new pre-auth slot.
    pub fn admit_pre_auth(&self, evict_hook: Option<Box<dyn FnOnce() + Send>>) -> Result<ControlClientSlotGuard, ControlAdmissionError> {
        if self.inner.authenticated_count.load(Ordering::Acquire) >= self.inner.max_authenticated {
            return Err(ControlAdmissionError::AuthenticatedPoolFull);
        }
        if self.inner.max_pre_auth == 0 {
            return Err(ControlAdmissionError::PreAuthDisabled);
        }
        if self.inner.live_pre_auth_threads.load(Ordering::Acquire) >= self.inner.max_live_pre_auth_threads {
            return Err(ControlAdmissionError::LiveThreadCeilingReached);
        }
        let mut evicted_hooks: Vec<Box<dyn FnOnce() + Send>> = Vec::new();
        let (id, evicted) = {
            let Ok(mut queue) = self.inner.pre_auth_queue.lock() else {
                return Err(ControlAdmissionError::QueueLockPoisoned);
            };
            if self.inner.authenticated_count.load(Ordering::Acquire) >= self.inner.max_authenticated {
                return Err(ControlAdmissionError::AuthenticatedPoolFull);
            }
            if self.inner.live_pre_auth_threads.load(Ordering::Acquire) >= self.inner.max_live_pre_auth_threads {
                return Err(ControlAdmissionError::LiveThreadCeilingReached);
            }
            while queue.len() >= self.inner.max_pre_auth {
                if let Some(mut oldest) = queue.pop_front() {
                    oldest.evicted.store(true, Ordering::Release);
                    if let Some(hook) = oldest.evict_hook.take() {
                        evicted_hooks.push(hook);
                    }
                }
            }
            let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
            let evicted = Arc::new(AtomicBool::new(false));
            queue.push_back(PreAuthEntry { id, evicted: Arc::clone(&evicted), evict_hook });
            self.inner.live_pre_auth_threads.fetch_add(1, Ordering::AcqRel);
            (id, evicted)
        };
        for hook in evicted_hooks {
            hook();
        }
        Ok(ControlClientSlotGuard { pool: self.clone(), id, evicted, state: ControlClientSlotState::PreAuth })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlClientSlotState {
    PreAuth,
    Authenticated,
    Released,
}

/// RAII slot guard representing one client connection in either the pre-auth or authenticated pool.
pub struct ControlClientSlotGuard {
    pool: ControlClientPool,
    id: u64,
    evicted: Arc<AtomicBool>,
    state: ControlClientSlotState,
}

impl ControlClientSlotGuard {
    /// Whether this pre-auth slot has been evicted to make room for a newer connection.
    #[must_use]
    pub fn is_evicted(&self) -> bool {
        self.evicted.load(Ordering::Acquire)
    }

    /// Shared eviction flag observed by bounded pre-auth read loops.
    #[must_use]
    pub fn evicted_flag(&self) -> &Arc<AtomicBool> {
        &self.evicted
    }

    /// Whether this slot has already been promoted to the authenticated pool.
    #[must_use]
    pub fn is_authenticated(&self) -> bool {
        self.state == ControlClientSlotState::Authenticated
    }

    /// Promote this slot from the pre-auth queue into the authenticated pool.
    ///
    /// Idempotent once promoted. Returns `false` if the slot was already evicted or if the
    /// authenticated pool reached capacity concurrently.
    pub fn promote_to_authenticated(&mut self) -> bool {
        match self.state {
            ControlClientSlotState::Authenticated => return true,
            ControlClientSlotState::Released => return false,
            ControlClientSlotState::PreAuth => {}
        }
        if let Ok(mut queue) = self.pool.inner.pre_auth_queue.lock()
            && let Some(pos) = queue.iter().position(|entry| entry.id == self.id)
        {
            let _ = queue.remove(pos);
        }
        self.pool.inner.live_pre_auth_threads.fetch_sub(1, Ordering::AcqRel);
        if self.is_evicted() {
            self.state = ControlClientSlotState::Released;
            return false;
        }
        let max_auth = self.pool.inner.max_authenticated;
        let reserved =
            self.pool.inner.authenticated_count.try_update(Ordering::AcqRel, Ordering::Acquire, |c| (c < max_auth).then_some(c + 1)).is_ok();
        if reserved {
            self.state = ControlClientSlotState::Authenticated;
            true
        } else {
            self.state = ControlClientSlotState::Released;
            false
        }
    }
}

impl Drop for ControlClientSlotGuard {
    fn drop(&mut self) {
        match self.state {
            ControlClientSlotState::PreAuth => {
                if let Ok(mut queue) = self.pool.inner.pre_auth_queue.lock()
                    && let Some(pos) = queue.iter().position(|entry| entry.id == self.id)
                {
                    let _ = queue.remove(pos);
                }
                self.pool.inner.live_pre_auth_threads.fetch_sub(1, Ordering::AcqRel);
            }
            ControlClientSlotState::Authenticated => {
                self.pool.inner.authenticated_count.fetch_sub(1, Ordering::AcqRel);
            }
            ControlClientSlotState::Released => {}
        }
        self.state = ControlClientSlotState::Released;
    }
}
