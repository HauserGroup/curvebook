//! Internal wait-for graph, deadlock cycle detector, and wait-loop driver for
//! `curvebook_platform::sync`.
//!
//! Uncontended acquisitions and releases stay completely off the global `LockGraph` mutex by
//! tracking each thread's active holds in a per-thread [`ThreadSlot`] (`thread_local!`) and
//! exposing waiting-writer presence via `SyncCore::waiting_writers`. Only threads that actually
//! block on a contended lock enter the global `LockGraph` to register wait edges, snapshot active
//! holds from live [`ThreadSlot`]s, and run wait-for cycle detection (`CB-1189`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use super::{AcquireOptions, LockError, LockId, LockMode, RawTryResult, SyncCore, TryLockError, duration_to_ms_u64};

/// Monotonic generation bumped on wait-edge mutations and contended hold transitions (`CB-557`).
static EDGE_GEN: AtomicU64 = AtomicU64::new(1);

pub(super) fn bump_edge_gen() {
    EDGE_GEN.fetch_add(1, Ordering::Release);
}

#[derive(Debug, Clone, Copy)]
struct ThreadHold {
    lock_id: LockId,
    mode: LockMode,
    normal_holds: usize,
    long_job_holds: usize,
}

struct ThreadSlot {
    tid: ThreadId,
    label: Arc<str>,
    /// Per-thread held-lock list. Only mutated by the owning thread; read by other threads solely
    /// when they enter the contended slow path to snapshot active holders.
    #[allow(clippy::disallowed_types)]
    holds: std::sync::Mutex<Vec<ThreadHold>>,
}

thread_local! {
    static THREAD_SLOT: Arc<ThreadSlot> = {
        let current = std::thread::current();
        let tid = current.id();
        let label: Arc<str> = match current.name() {
            Some(name) if !name.is_empty() => Arc::from(format!("{name} ({tid:?})")),
            _ => Arc::from(format!("{tid:?}")),
        };
        let slot = Arc::new(ThreadSlot {
            tid,
            label,
            holds: {
                #[allow(clippy::disallowed_types)]
                std::sync::Mutex::new(Vec::new())
            },
        });
        register_thread_slot(Arc::downgrade(&slot));
        slot
    };
}

fn current_thread_slot() -> Option<Arc<ThreadSlot>> {
    THREAD_SLOT.try_with(Arc::clone).ok()
}

fn check_self_reentry_locked(
    holds: &[ThreadHold],
    lock_id: LockId,
    lock_name: &str,
    thread_label: &str,
    mode: LockMode,
    blocking: bool,
    has_waiting_writer: bool,
) -> Option<LockError> {
    let holder = holds.iter().find(|h| h.lock_id == lock_id)?;
    let incompatible = match (holder.mode, mode) {
        (LockMode::Exclusive, _) | (LockMode::Shared, LockMode::Exclusive) => true,
        (LockMode::Shared, LockMode::Shared) => blocking || has_waiting_writer,
    };
    if !incompatible {
        return None;
    }
    let detail = format!("{thread_label} already holds `{lock_name}` ({}) and requested {}", holder.mode.as_str(), mode.as_str());
    Some(LockError::WouldDeadlock { lock_name: lock_name.to_owned(), cycle: vec![detail] })
}

fn add_hold_locked(holds: &mut Vec<ThreadHold>, lock_id: LockId, mode: LockMode, is_long_job: bool) {
    if let Some(existing) = holds.iter_mut().find(|h| h.lock_id == lock_id) {
        if mode == LockMode::Exclusive {
            existing.mode = LockMode::Exclusive;
        }
        if is_long_job {
            existing.long_job_holds += 1;
        } else {
            existing.normal_holds += 1;
        }
        return;
    }
    holds.push(ThreadHold { lock_id, mode, normal_holds: usize::from(!is_long_job), long_job_holds: usize::from(is_long_job) });
}

fn remove_hold_locked(holds: &mut Vec<ThreadHold>, lock_id: LockId, is_long_job: bool) {
    let Some((pos, holder)) = holds.iter_mut().enumerate().find(|(_, h)| h.lock_id == lock_id) else {
        return;
    };
    if is_long_job {
        holder.long_job_holds = holder.long_job_holds.saturating_sub(1);
    } else {
        holder.normal_holds = holder.normal_holds.saturating_sub(1);
    }
    if holder.normal_holds == 0 && holder.long_job_holds == 0 {
        holds.swap_remove(pos);
    }
}

struct LockNeighborReq<'a> {
    lid: LockId,
    lock_name: &'a str,
    req_mode: LockMode,
}

#[derive(Debug, Clone)]
struct HolderInfo {
    thread_id: ThreadId,
    thread_label: Arc<str>,
    mode: LockMode,
    long_job_holds: usize,
}

#[derive(Debug, Clone)]
struct WaitTarget {
    lock_id: LockId,
    lock_name: String,
    mode: LockMode,
    thread_label: Arc<str>,
}

#[derive(Default)]
struct LockGraph {
    /// Registered live thread slots used on the contended slow path to snapshot active holds.
    thread_slots: Vec<Weak<ThreadSlot>>,
    /// Threads currently waiting for an exclusive lock on each contended lock (`CB-557`).
    waiting_writers: HashMap<LockId, Vec<(ThreadId, Arc<str>)>>,
    /// Per-thread wait stack so nested acquisitions inside `on_contention` callbacks do not
    /// clobber the outer wait edge (`CB-500`).
    waiting_on: HashMap<ThreadId, Vec<WaitTarget>>,
}

struct WaitSnapshot {
    holder_is_long_job: bool,
    writer_blocking_shared: bool,
    holder_labels: Vec<String>,
    edge_gen: u64,
}

enum FastAttempt<G> {
    Acquired(G),
    WouldBlock,
    Err(LockError),
}

enum BfsNode {
    Lock(LockId, String, LockMode, usize),
    Thread(ThreadId, usize),
}

impl LockGraph {
    fn register_thread_slot(&mut self, slot: Weak<ThreadSlot>) {
        if self.thread_slots.len() >= 64 {
            self.thread_slots.retain(|w| w.strong_count() > 0);
        }
        self.thread_slots.push(slot);
    }

    fn snapshot_holders(&mut self) -> HashMap<LockId, Vec<HolderInfo>> {
        let mut by_lock: HashMap<LockId, Vec<HolderInfo>> = HashMap::new();
        self.thread_slots.retain(|weak| {
            let Some(slot) = weak.upgrade() else {
                return false;
            };
            let holds = slot.holds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for h in holds.iter() {
                by_lock.entry(h.lock_id).or_default().push(HolderInfo {
                    thread_id: slot.tid,
                    thread_label: Arc::clone(&slot.label),
                    mode: h.mode,
                    long_job_holds: h.long_job_holds,
                });
            }
            true
        });
        by_lock
    }

    fn remove_lock(&mut self, lock_id: LockId) {
        if self.waiting_writers.remove(&lock_id).is_some() {
            bump_edge_gen();
        }
    }

    fn has_waiting_writer(&self, lock_id: LockId) -> bool {
        self.waiting_writers.get(&lock_id).is_some_and(|writers| !writers.is_empty())
    }

    fn find_wait_cycle(
        &self,
        holders_by_lock: &HashMap<LockId, Vec<HolderInfo>>,
        lock_id: LockId,
        lock_name: &str,
        tid: ThreadId,
        thread_label: &str,
        mode: LockMode,
    ) -> Option<Vec<String>> {
        let mut bfs = BfsState {
            steps: vec![(None, format!("{thread_label} wants `{lock_name}` ({})", mode.as_str()))],
            queue: VecDeque::new(),
            visited_threads: HashSet::new(),
        };
        let mut visited_locks = HashSet::new();

        visited_locks.insert((lock_id, mode));
        bfs.queue.push_back(BfsNode::Lock(lock_id, lock_name.to_owned(), mode, 0));

        while let Some(node) = bfs.queue.pop_front() {
            match node {
                BfsNode::Lock(lid, lname, req_mode, parent_idx) => {
                    if let Some(cycle) =
                        self.expand_lock_neighbors(holders_by_lock, LockNeighborReq { lid, lock_name: &lname, req_mode }, parent_idx, tid, &mut bfs)
                    {
                        return Some(cycle);
                    }
                }
                BfsNode::Thread(cur_tid, parent_idx) => {
                    if let Some(wait_stack) = self.waiting_on.get(&cur_tid) {
                        for wt in wait_stack {
                            let step_idx = bfs.steps.len();
                            bfs.steps.push((Some(parent_idx), format!("{} waits for `{}` ({})", wt.thread_label, wt.lock_name, wt.mode.as_str())));
                            if visited_locks.insert((wt.lock_id, wt.mode)) {
                                bfs.queue.push_back(BfsNode::Lock(wt.lock_id, wt.lock_name.clone(), wt.mode, step_idx));
                            }
                        }
                    }
                }
            }
        }
        None
    }

    fn expand_lock_neighbors(
        &self,
        holders_by_lock: &HashMap<LockId, Vec<HolderInfo>>,
        req: LockNeighborReq<'_>,
        parent_idx: usize,
        requester_tid: ThreadId,
        bfs: &mut BfsState,
    ) -> Option<Vec<String>> {
        let LockNeighborReq { lid, lock_name, req_mode } = req;
        if let Some(holders) = holders_by_lock.get(&lid) {
            for holder in holders {
                if req_mode == LockMode::Shared && holder.mode == LockMode::Shared {
                    continue;
                }
                let step_idx = bfs.steps.len();
                bfs.steps.push((Some(parent_idx), format!("`{lock_name}` held by {}", holder.thread_label)));
                if holder.thread_id == requester_tid {
                    return Some(reconstruct_cycle(&bfs.steps, step_idx));
                }
                if bfs.visited_threads.insert(holder.thread_id) {
                    bfs.queue.push_back(BfsNode::Thread(holder.thread_id, step_idx));
                }
            }
        }
        if req_mode == LockMode::Shared
            && let Some(writers) = self.waiting_writers.get(&lid)
        {
            for (wtid, wlabel) in writers {
                let step_idx = bfs.steps.len();
                bfs.steps.push((Some(parent_idx), format!("`{lock_name}` has waiting writer {wlabel}")));
                if *wtid == requester_tid {
                    return Some(reconstruct_cycle(&bfs.steps, step_idx));
                }
                if bfs.visited_threads.insert(*wtid) {
                    bfs.queue.push_back(BfsNode::Thread(*wtid, step_idx));
                }
            }
        }
        None
    }

    fn remove_waiting_writer(&mut self, core: &SyncCore, tid: ThreadId) {
        if let Some(writers) = self.waiting_writers.get_mut(&core.slot.id) {
            let before = writers.len();
            writers.retain(|(t, _)| *t != tid);
            let removed = before.saturating_sub(writers.len());
            if removed > 0 {
                core.waiting_writers.fetch_sub(removed, Ordering::Release);
            }
            if writers.is_empty() {
                self.waiting_writers.remove(&core.slot.id);
            }
        }
    }

    fn register_wait(&mut self, core: &SyncCore, tid: ThreadId, mode: LockMode, thread_label: &Arc<str>) {
        let lock_id = core.slot.id;
        let stack = self.waiting_on.entry(tid).or_default();
        if let Some(existing) = stack.iter_mut().rev().find(|w| w.lock_id == lock_id) {
            if existing.mode == mode {
                return;
            }
            let old_mode = existing.mode;
            existing.mode = mode;
            if old_mode == LockMode::Exclusive {
                self.remove_waiting_writer(core, tid);
            }
        } else {
            stack.push(WaitTarget { lock_id, lock_name: core.name.clone(), mode, thread_label: Arc::clone(thread_label) });
        }
        if mode == LockMode::Exclusive {
            let writers = self.waiting_writers.entry(lock_id).or_default();
            if !writers.iter().any(|(t, _)| *t == tid) {
                writers.push((tid, Arc::clone(thread_label)));
                core.waiting_writers.fetch_add(1, Ordering::Release);
            }
        }
        bump_edge_gen();
    }

    fn cancel_wait(&mut self, core: &SyncCore, tid: ThreadId, mode: LockMode) -> bool {
        let lock_id = core.slot.id;
        let Some(stack) = self.waiting_on.get_mut(&tid) else {
            return false;
        };
        let Some(pos) = stack.iter().rposition(|w| w.lock_id == lock_id) else {
            return false;
        };
        let Some(removed) = stack.try_remove(pos) else {
            return false;
        };
        if stack.is_empty() {
            self.waiting_on.remove(&tid);
        }
        if removed.mode == LockMode::Exclusive {
            self.remove_waiting_writer(core, tid);
        }
        bump_edge_gen();
        mode == LockMode::Exclusive
    }
}

fn reconstruct_cycle(steps: &[(Option<usize>, String)], tail: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = Some(tail);
    while let Some(idx) = cur {
        let Some((parent, text)) = steps.get(idx) else {
            break;
        };
        out.push(text.clone());
        cur = *parent;
    }
    out.reverse();
    out
}

#[allow(clippy::disallowed_types)]
fn with_graph<R>(f: impl FnOnce(&mut LockGraph) -> R) -> R {
    static GRAPH: OnceLock<std::sync::Mutex<LockGraph>> = OnceLock::new();
    let mu = GRAPH.get_or_init(|| std::sync::Mutex::new(LockGraph::default()));
    let mut guard = mu.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(&mut guard)
}

fn register_thread_slot(slot: Weak<ThreadSlot>) {
    with_graph(|g| g.register_thread_slot(slot));
}

pub(super) fn remove_lock(lock_id: LockId) {
    with_graph(|g| g.remove_lock(lock_id));
}

pub(super) fn release_hold(lock_id: LockId, is_long_job: bool) {
    let _ = THREAD_SLOT.try_with(|slot| {
        let mut holds = slot.holds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        remove_hold_locked(&mut holds, lock_id, is_long_job);
    });
}

fn try_fast_on_slot<G>(slot: &ThreadSlot, core: &SyncCore, opts: AcquireOptions, try_raw: &mut impl FnMut() -> RawTryResult<G>) -> FastAttempt<G> {
    let mut holds = slot.holds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let has_waiting_writer = core.waiting_writers.load(Ordering::Acquire) > 0;
    if let Some(err) = check_self_reentry_locked(&holds, core.slot.id, &core.name, &slot.label, opts.mode, false, has_waiting_writer) {
        return FastAttempt::Err(err);
    }
    if opts.mode == LockMode::Shared && has_waiting_writer {
        return FastAttempt::WouldBlock;
    }
    match try_raw() {
        RawTryResult::Acquired(guard) => {
            add_hold_locked(&mut holds, core.slot.id, opts.mode, opts.is_long_job);
            drop(holds);
            if core.waiter_count.load(Ordering::Acquire) > 0 {
                bump_edge_gen();
            }
            FastAttempt::Acquired(guard)
        }
        RawTryResult::WouldBlock => FastAttempt::WouldBlock,
        RawTryResult::Poisoned => FastAttempt::Err(LockError::Poisoned { lock_name: core.name.clone() }),
    }
}

fn try_raw_fallback<G>(core: &SyncCore, opts: AcquireOptions, try_raw: &mut impl FnMut() -> RawTryResult<G>) -> FastAttempt<G> {
    if opts.mode == LockMode::Shared && core.waiting_writers.load(Ordering::Acquire) > 0 {
        return FastAttempt::WouldBlock;
    }
    match try_raw() {
        RawTryResult::Acquired(guard) => FastAttempt::Acquired(guard),
        RawTryResult::WouldBlock => FastAttempt::WouldBlock,
        RawTryResult::Poisoned => FastAttempt::Err(LockError::Poisoned { lock_name: core.name.clone() }),
    }
}

pub(super) fn try_acquire<G>(core: &SyncCore, opts: AcquireOptions, mut try_raw: impl FnMut() -> RawTryResult<G>) -> Result<G, TryLockError> {
    let attempt = match THREAD_SLOT.try_with(|slot| try_fast_on_slot(slot, core, opts, &mut try_raw)) {
        Ok(res) => res,
        Err(_) => try_raw_fallback(core, opts, &mut try_raw),
    };
    match attempt {
        FastAttempt::Acquired(guard) => Ok(guard),
        FastAttempt::WouldBlock => Err(TryLockError::WouldBlock),
        FastAttempt::Err(LockError::WouldDeadlock { lock_name, cycle }) => Err(TryLockError::WouldDeadlock { lock_name, cycle }),
        FastAttempt::Err(LockError::Poisoned { lock_name }) => Err(TryLockError::Poisoned { lock_name }),
        FastAttempt::Err(LockError::TimedOut { .. }) => Err(TryLockError::WouldBlock),
    }
}

struct WaitRegistrationGuard<'a> {
    core: &'a SyncCore,
    tid: ThreadId,
    mode: LockMode,
    active: bool,
}

impl<'a> WaitRegistrationGuard<'a> {
    fn new(core: &'a SyncCore, tid: ThreadId, mode: LockMode) -> Self {
        core.slot.had_contention.store(true, Ordering::Release);
        core.waiter_count.fetch_add(1, Ordering::SeqCst);
        Self { core, tid, mode, active: false }
    }
}

impl Drop for WaitRegistrationGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            let notify_readers = with_graph(|g| g.cancel_wait(self.core, self.tid, self.mode));
            if notify_readers {
                self.core.bump_seq_and_notify_all();
            }
        }
        self.core.waiter_count.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn acquire<G>(core: &SyncCore, opts: AcquireOptions, mut try_raw: impl FnMut() -> RawTryResult<G>) -> Result<G, LockError> {
    let fast = match THREAD_SLOT.try_with(|slot| try_fast_on_slot(slot, core, opts, &mut try_raw)) {
        Ok(res) => res,
        Err(_) => try_raw_fallback(core, opts, &mut try_raw),
    };
    match fast {
        FastAttempt::Acquired(guard) => return Ok(guard),
        FastAttempt::Err(err) => return Err(err),
        FastAttempt::WouldBlock => {}
    }

    let slot = current_thread_slot();
    let (tid, thread_label) = match slot.as_ref() {
        Some(s) => (s.tid, Arc::clone(&s.label)),
        None => {
            let current = std::thread::current();
            let tid = current.id();
            (tid, Arc::from(format!("{tid:?}")))
        }
    };

    let wait_started = Instant::now();
    let mut non_long_job_since: Option<Instant> = None;
    let mut warned = false;
    let mut last_bfs_gen: Option<u64> = None;
    let mut wait_guard = WaitRegistrationGuard::new(core, tid, opts.mode);

    loop {
        let snapshot = prepare_wait_iteration(core, opts, slot.as_deref(), tid, &thread_label, warned, last_bfs_gen)?;
        wait_guard.active = true;
        last_bfs_gen = Some(snapshot.edge_gen);
        let observed_seq = core.wait_seq();

        if !snapshot.writer_blocking_shared {
            match try_acquire_from_wait(core, opts, slot.as_deref(), tid, &mut try_raw) {
                FastAttempt::Acquired(guard) => {
                    wait_guard.active = false;
                    return Ok(guard);
                }
                FastAttempt::Err(err) => {
                    wait_guard.active = false;
                    return Err(err);
                }
                FastAttempt::WouldBlock => {}
            }
        }

        let now = Instant::now();
        if snapshot.holder_is_long_job {
            non_long_job_since = None;
            let step = core.limits.warn_limit.max(Duration::from_millis(5)).min(Duration::from_millis(50));
            core.wait_for_seq_change(observed_seq, step);
            continue;
        }

        let nl_start = *non_long_job_since.get_or_insert(now);
        let elapsed = now.saturating_duration_since(nl_start);
        if !warned && elapsed >= core.limits.warn_limit {
            warned = true;
            core.emit_contention_report(elapsed, &thread_label, snapshot.holder_labels);
        }
        if elapsed >= core.limits.wait_timeout {
            let waiter = WaiterCtx { core, opts, slot: slot.as_deref(), tid };
            let res = handle_timeout(&waiter, snapshot.writer_blocking_shared, wait_started, now, &mut try_raw);
            wait_guard.active = false;
            return res;
        }

        let next_deadline = if warned { core.limits.wait_timeout } else { core.limits.warn_limit.min(core.limits.wait_timeout) };
        let step = next_deadline.saturating_sub(elapsed);
        if !step.is_zero() {
            core.wait_for_seq_change(observed_seq, step);
        }
    }
}

fn prepare_wait_iteration(
    core: &SyncCore,
    opts: AcquireOptions,
    slot: Option<&ThreadSlot>,
    tid: ThreadId,
    thread_label: &Arc<str>,
    warned: bool,
    last_bfs_gen: Option<u64>,
) -> Result<WaitSnapshot, LockError> {
    let mut notify_readers = false;
    let result = with_graph(|g| {
        if let Some(s) = slot {
            let holds = s.holds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let has_waiting_writer = g.has_waiting_writer(core.slot.id);
            if let Some(err) = check_self_reentry_locked(&holds, core.slot.id, &core.name, thread_label, opts.mode, true, has_waiting_writer) {
                drop(holds);
                notify_readers = g.cancel_wait(core, tid, opts.mode);
                return Err(err);
            }
        }
        let holders_by_lock = g.snapshot_holders();
        let cur_gen = EDGE_GEN.load(Ordering::Acquire);
        if last_bfs_gen != Some(cur_gen)
            && let Some(cycle) = g.find_wait_cycle(&holders_by_lock, core.slot.id, &core.name, tid, thread_label, opts.mode)
        {
            notify_readers = g.cancel_wait(core, tid, opts.mode);
            return Err(LockError::WouldDeadlock { lock_name: core.name.clone(), cycle });
        }
        g.register_wait(core, tid, opts.mode, thread_label);
        let lock_holders = holders_by_lock.get(&core.slot.id);
        let holder_is_long_job = lock_holders.is_some_and(|hs| hs.iter().any(|h| h.long_job_holds > 0));
        let writer_blocking_shared = opts.mode == LockMode::Shared && g.has_waiting_writer(core.slot.id);
        let holder_labels = if !holder_is_long_job && !warned {
            lock_holders.map(|hs| hs.iter().map(|h| h.thread_label.to_string()).collect()).unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(WaitSnapshot { holder_is_long_job, writer_blocking_shared, holder_labels, edge_gen: EDGE_GEN.load(Ordering::Acquire) })
    });
    if notify_readers {
        core.bump_seq_and_notify_all();
    }
    result
}

fn try_acquire_from_wait<G>(
    core: &SyncCore,
    opts: AcquireOptions,
    slot: Option<&ThreadSlot>,
    tid: ThreadId,
    try_raw: &mut impl FnMut() -> RawTryResult<G>,
) -> FastAttempt<G> {
    let mut notify_readers = false;
    let attempt = with_graph(|g| match try_raw() {
        RawTryResult::Acquired(guard) => {
            let _ = g.cancel_wait(core, tid, opts.mode);
            if let Some(s) = slot {
                let mut holds = s.holds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                add_hold_locked(&mut holds, core.slot.id, opts.mode, opts.is_long_job);
            }
            FastAttempt::Acquired(guard)
        }
        RawTryResult::WouldBlock => FastAttempt::WouldBlock,
        RawTryResult::Poisoned => {
            notify_readers = g.cancel_wait(core, tid, opts.mode);
            FastAttempt::Err(LockError::Poisoned { lock_name: core.name.clone() })
        }
    });
    if notify_readers {
        core.bump_seq_and_notify_all();
    }
    attempt
}

struct BfsState {
    steps: Vec<(Option<usize>, String)>,
    queue: VecDeque<BfsNode>,
    visited_threads: HashSet<ThreadId>,
}

struct WaiterCtx<'a> {
    core: &'a SyncCore,
    opts: AcquireOptions,
    slot: Option<&'a ThreadSlot>,
    tid: ThreadId,
}

fn handle_timeout<G>(
    waiter: &WaiterCtx<'_>,
    writer_blocking_shared: bool,
    wait_started: Instant,
    now: Instant,
    try_raw: &mut impl FnMut() -> RawTryResult<G>,
) -> Result<G, LockError> {
    if !writer_blocking_shared {
        match try_acquire_from_wait(waiter.core, waiter.opts, waiter.slot, waiter.tid, try_raw) {
            FastAttempt::Acquired(guard) => return Ok(guard),
            FastAttempt::Err(err) => return Err(err),
            FastAttempt::WouldBlock => {}
        }
    }
    let notify_readers = with_graph(|g| g.cancel_wait(waiter.core, waiter.tid, waiter.opts.mode));
    if notify_readers {
        waiter.core.bump_seq_and_notify_all();
    }
    Err(LockError::TimedOut { lock_name: waiter.core.name.clone(), wait_ms: duration_to_ms_u64(now.saturating_duration_since(wait_started)) })
}
