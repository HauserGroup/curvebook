//! Internal wait-for graph, deadlock cycle detector, and wait-loop driver for
//! `curvebook_platform::sync`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use super::{AcquireOptions, LockError, LockId, LockMode, RawTryResult, SyncCore, TryLockError, duration_to_ms_u64};

thread_local! {
    static CACHED_THREAD_LABEL: Arc<str> = {
        let current = std::thread::current();
        let tid = current.id();
        let label = match current.name() {
            Some(name) if !name.is_empty() => format!("{name} ({tid:?})"),
            _ => format!("{tid:?}"),
        };
        Arc::from(label)
    };
}

fn current_thread_identity() -> (ThreadId, Arc<str>) {
    let tid = std::thread::current().id();
    let label = CACHED_THREAD_LABEL.with(Arc::clone);
    (tid, label)
}

#[derive(Debug, Clone)]
struct HolderRecord {
    thread_id: ThreadId,
    thread_label: Arc<str>,
    mode: LockMode,
    normal_holds: usize,
    long_job_holds: usize,
}

#[derive(Debug, Clone)]
struct WaitTarget {
    lock_id: LockId,
    lock_name: String,
    mode: LockMode,
    thread_label: Arc<str>,
}

#[derive(Debug, Default)]
struct LockEntry {
    name: String,
    holders: Vec<HolderRecord>,
    /// Threads currently waiting for an exclusive lock on this lock (`CB-557`).
    waiting_writers: Vec<(ThreadId, Arc<str>)>,
}

#[derive(Debug, Default)]
struct LockGraph {
    locks: HashMap<LockId, LockEntry>,
    /// Per-thread wait stack so nested acquisitions inside `on_contention` callbacks do not
    /// clobber the outer wait edge (`CB-500`).
    waiting_on: HashMap<ThreadId, Vec<WaitTarget>>,
    /// Monotonic generation bumped on every hold/wait edge mutation (`CB-557`).
    edge_gen: u64,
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
    Lock(LockId, LockMode, usize),
    Thread(ThreadId, usize),
}

impl LockGraph {
    fn bump_edge_gen(&mut self) {
        self.edge_gen = self.edge_gen.wrapping_add(1);
    }

    fn remove_lock(&mut self, lock_id: LockId) {
        if self.locks.remove(&lock_id).is_some() {
            self.bump_edge_gen();
        }
    }

    fn has_waiting_writer(&self, lock_id: LockId) -> bool {
        self.locks.get(&lock_id).is_some_and(|entry| !entry.waiting_writers.is_empty())
    }

    fn has_long_job_holder(&self, lock_id: LockId) -> bool {
        self.locks.get(&lock_id).is_some_and(|entry| entry.holders.iter().any(|h| h.long_job_holds > 0))
    }

    fn holder_labels(&self, lock_id: LockId) -> Vec<String> {
        self.locks.get(&lock_id).map(|entry| entry.holders.iter().map(|h| h.thread_label.to_string()).collect()).unwrap_or_default()
    }

    fn check_self_reentry(
        &self,
        lock_id: LockId,
        lock_name: &str,
        tid: ThreadId,
        thread_label: &str,
        mode: LockMode,
        blocking: bool,
    ) -> Option<LockError> {
        let entry = self.locks.get(&lock_id)?;
        let holder = entry.holders.iter().find(|h| h.thread_id == tid)?;
        let incompatible = match (holder.mode, mode) {
            (LockMode::Exclusive, _) | (LockMode::Shared, LockMode::Exclusive) => true,
            (LockMode::Shared, LockMode::Shared) => blocking || self.has_waiting_writer(lock_id),
        };
        if !incompatible {
            return None;
        }
        let detail = format!("{thread_label} already holds `{lock_name}` ({}) and requested {}", holder.mode.as_str(), mode.as_str());
        Some(LockError::WouldDeadlock { lock_name: lock_name.to_owned(), cycle: vec![detail] })
    }

    fn find_wait_cycle(&self, lock_id: LockId, lock_name: &str, tid: ThreadId, thread_label: &str, mode: LockMode) -> Option<Vec<String>> {
        let mut bfs = BfsState {
            steps: vec![(None, format!("{thread_label} wants `{lock_name}` ({})", mode.as_str()))],
            queue: VecDeque::new(),
            visited_threads: HashSet::new(),
        };
        let mut visited_locks = HashSet::new();

        visited_locks.insert((lock_id, mode));
        bfs.queue.push_back(BfsNode::Lock(lock_id, mode, 0));

        while let Some(node) = bfs.queue.pop_front() {
            match node {
                BfsNode::Lock(lid, req_mode, parent_idx) => {
                    if let Some(cycle) = self.expand_lock_neighbors(lid, req_mode, parent_idx, tid, &mut bfs) {
                        return Some(cycle);
                    }
                }
                BfsNode::Thread(cur_tid, parent_idx) => {
                    if let Some(wait_stack) = self.waiting_on.get(&cur_tid) {
                        for wt in wait_stack {
                            let step_idx = bfs.steps.len();
                            bfs.steps.push((Some(parent_idx), format!("{} waits for `{}` ({})", wt.thread_label, wt.lock_name, wt.mode.as_str())));
                            if visited_locks.insert((wt.lock_id, wt.mode)) {
                                bfs.queue.push_back(BfsNode::Lock(wt.lock_id, wt.mode, step_idx));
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
        lid: LockId,
        req_mode: LockMode,
        parent_idx: usize,
        requester_tid: ThreadId,
        bfs: &mut BfsState,
    ) -> Option<Vec<String>> {
        let entry = self.locks.get(&lid)?;
        for holder in &entry.holders {
            if req_mode == LockMode::Shared && holder.mode == LockMode::Shared {
                continue;
            }
            let step_idx = bfs.steps.len();
            bfs.steps.push((Some(parent_idx), format!("`{}` held by {}", entry.name, holder.thread_label)));
            if holder.thread_id == requester_tid {
                return Some(reconstruct_cycle(&bfs.steps, step_idx));
            }
            if bfs.visited_threads.insert(holder.thread_id) {
                bfs.queue.push_back(BfsNode::Thread(holder.thread_id, step_idx));
            }
        }
        if req_mode == LockMode::Shared {
            for (wtid, wlabel) in &entry.waiting_writers {
                let step_idx = bfs.steps.len();
                bfs.steps.push((Some(parent_idx), format!("`{}` has waiting writer {wlabel}", entry.name)));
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

    fn add_hold(&mut self, lock_id: LockId, lock_name: &str, tid: ThreadId, thread_label: &Arc<str>, mode: LockMode, is_long_job: bool) {
        let entry =
            self.locks.entry(lock_id).or_insert_with(|| LockEntry { name: lock_name.to_owned(), holders: Vec::new(), waiting_writers: Vec::new() });
        if let Some(existing) = entry.holders.iter_mut().find(|h| h.thread_id == tid) {
            if mode == LockMode::Exclusive {
                existing.mode = LockMode::Exclusive;
            }
            if is_long_job {
                existing.long_job_holds += 1;
            } else {
                existing.normal_holds += 1;
            }
            self.bump_edge_gen();
            return;
        }
        entry.holders.push(HolderRecord {
            thread_id: tid,
            thread_label: Arc::clone(thread_label),
            mode,
            normal_holds: usize::from(!is_long_job),
            long_job_holds: usize::from(is_long_job),
        });
        self.bump_edge_gen();
    }

    fn remove_hold(&mut self, lock_id: LockId, tid: ThreadId, is_long_job: bool) {
        let Some(entry) = self.locks.get_mut(&lock_id) else {
            return;
        };
        let Some((pos, holder)) = entry.holders.iter_mut().enumerate().find(|(_, h)| h.thread_id == tid) else {
            return;
        };
        if is_long_job {
            holder.long_job_holds = holder.long_job_holds.saturating_sub(1);
        } else {
            holder.normal_holds = holder.normal_holds.saturating_sub(1);
        }
        if holder.normal_holds == 0 && holder.long_job_holds == 0 {
            entry.holders.swap_remove(pos);
        }
        self.bump_edge_gen();
    }

    fn register_wait(&mut self, tid: ThreadId, lock_id: LockId, lock_name: &str, mode: LockMode, thread_label: &Arc<str>) {
        let stack = self.waiting_on.entry(tid).or_default();
        if let Some(existing) = stack.iter_mut().rev().find(|w| w.lock_id == lock_id) {
            if existing.mode == mode {
                return;
            }
            let old_mode = existing.mode;
            existing.mode = mode;
            if old_mode == LockMode::Exclusive
                && let Some(entry) = self.locks.get_mut(&lock_id)
            {
                entry.waiting_writers.retain(|(t, _)| *t != tid);
            }
        } else {
            stack.push(WaitTarget { lock_id, lock_name: lock_name.to_owned(), mode, thread_label: Arc::clone(thread_label) });
        }
        if mode == LockMode::Exclusive {
            let entry = self.locks.entry(lock_id).or_insert_with(|| LockEntry {
                name: lock_name.to_owned(),
                holders: Vec::new(),
                waiting_writers: Vec::new(),
            });
            if !entry.waiting_writers.iter().any(|(t, _)| *t == tid) {
                entry.waiting_writers.push((tid, Arc::clone(thread_label)));
            }
        }
        self.bump_edge_gen();
    }

    fn cancel_wait(&mut self, tid: ThreadId, lock_id: LockId, mode: LockMode) -> bool {
        let Some(stack) = self.waiting_on.get_mut(&tid) else {
            return false;
        };
        let Some(pos) = stack.iter().rposition(|w| w.lock_id == lock_id) else {
            return false;
        };
        let removed = stack.remove(pos);
        if stack.is_empty() {
            self.waiting_on.remove(&tid);
        }
        if removed.mode == LockMode::Exclusive
            && let Some(entry) = self.locks.get_mut(&lock_id)
        {
            entry.waiting_writers.retain(|(t, _)| *t != tid);
        }
        self.bump_edge_gen();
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

pub(super) fn remove_lock(lock_id: LockId) {
    with_graph(|g| g.remove_lock(lock_id));
}

pub(super) fn release_hold(lock_id: LockId, is_long_job: bool) {
    let tid = std::thread::current().id();
    with_graph(|g| g.remove_hold(lock_id, tid, is_long_job));
}

pub(super) fn try_acquire<G>(core: &SyncCore, opts: AcquireOptions, mut try_raw: impl FnMut() -> RawTryResult<G>) -> Result<G, TryLockError> {
    let (tid, thread_label) = current_thread_identity();
    with_graph(|g| {
        if let Some(LockError::WouldDeadlock { lock_name, cycle }) =
            g.check_self_reentry(core.slot.id, &core.name, tid, &thread_label, opts.mode, false)
        {
            return Err(TryLockError::WouldDeadlock { lock_name, cycle });
        }
        if opts.mode == LockMode::Shared && g.has_waiting_writer(core.slot.id) {
            return Err(TryLockError::WouldBlock);
        }
        match try_raw() {
            RawTryResult::Acquired(guard) => {
                g.add_hold(core.slot.id, &core.name, tid, &thread_label, opts.mode, opts.is_long_job);
                Ok(guard)
            }
            RawTryResult::WouldBlock => Err(TryLockError::WouldBlock),
            RawTryResult::Poisoned => Err(TryLockError::Poisoned { lock_name: core.name.clone() }),
        }
    })
}

struct WaitRegistrationGuard<'a> {
    core: &'a SyncCore,
    tid: ThreadId,
    mode: LockMode,
    active: bool,
}

impl<'a> WaitRegistrationGuard<'a> {
    fn new(core: &'a SyncCore, tid: ThreadId, mode: LockMode) -> Self {
        core.waiter_count.fetch_add(1, Ordering::SeqCst);
        Self { core, tid, mode, active: false }
    }
}

impl Drop for WaitRegistrationGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            let notify_readers = with_graph(|g| g.cancel_wait(self.tid, self.core.slot.id, self.mode));
            if notify_readers {
                self.core.bump_seq_and_notify_all();
            }
        }
        self.core.waiter_count.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn acquire<G>(core: &SyncCore, opts: AcquireOptions, mut try_raw: impl FnMut() -> RawTryResult<G>) -> Result<G, LockError> {
    let (tid, thread_label) = current_thread_identity();
    match try_fast_acquire(core, opts, tid, &thread_label, &mut try_raw) {
        FastAttempt::Acquired(guard) => return Ok(guard),
        FastAttempt::Err(err) => return Err(err),
        FastAttempt::WouldBlock => {}
    }

    let wait_started = Instant::now();
    let mut non_long_job_since: Option<Instant> = None;
    let mut warned = false;
    let mut last_bfs_gen: Option<u64> = None;
    let mut wait_guard = WaitRegistrationGuard::new(core, tid, opts.mode);

    loop {
        let snapshot = prepare_wait_iteration(core, opts, tid, &thread_label, warned, last_bfs_gen)?;
        wait_guard.active = true;
        last_bfs_gen = Some(snapshot.edge_gen);
        let observed_seq = core.wait_seq();

        if !snapshot.writer_blocking_shared {
            match try_acquire_from_wait(core, opts, tid, &thread_label, &mut try_raw) {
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
            let waiter = WaiterCtx { core, opts, tid, thread_label: &thread_label };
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

fn try_fast_acquire<G>(
    core: &SyncCore,
    opts: AcquireOptions,
    tid: ThreadId,
    thread_label: &Arc<str>,
    try_raw: &mut impl FnMut() -> RawTryResult<G>,
) -> FastAttempt<G> {
    with_graph(|g| {
        if let Some(err) = g.check_self_reentry(core.slot.id, &core.name, tid, thread_label, opts.mode, false) {
            return FastAttempt::Err(err);
        }
        if opts.mode == LockMode::Shared && g.has_waiting_writer(core.slot.id) {
            return FastAttempt::WouldBlock;
        }
        match try_raw() {
            RawTryResult::Acquired(guard) => {
                g.add_hold(core.slot.id, &core.name, tid, thread_label, opts.mode, opts.is_long_job);
                FastAttempt::Acquired(guard)
            }
            RawTryResult::WouldBlock => FastAttempt::WouldBlock,
            RawTryResult::Poisoned => FastAttempt::Err(LockError::Poisoned { lock_name: core.name.clone() }),
        }
    })
}

fn prepare_wait_iteration(
    core: &SyncCore,
    opts: AcquireOptions,
    tid: ThreadId,
    thread_label: &Arc<str>,
    warned: bool,
    last_bfs_gen: Option<u64>,
) -> Result<WaitSnapshot, LockError> {
    let mut notify_readers = false;
    let result = with_graph(|g| {
        if let Some(err) = g.check_self_reentry(core.slot.id, &core.name, tid, thread_label, opts.mode, true) {
            notify_readers = g.cancel_wait(tid, core.slot.id, opts.mode);
            return Err(err);
        }
        if last_bfs_gen != Some(g.edge_gen)
            && let Some(cycle) = g.find_wait_cycle(core.slot.id, &core.name, tid, thread_label, opts.mode)
        {
            notify_readers = g.cancel_wait(tid, core.slot.id, opts.mode);
            return Err(LockError::WouldDeadlock { lock_name: core.name.clone(), cycle });
        }
        g.register_wait(tid, core.slot.id, &core.name, opts.mode, thread_label);
        let holder_is_long_job = g.has_long_job_holder(core.slot.id);
        let writer_blocking_shared = opts.mode == LockMode::Shared && g.has_waiting_writer(core.slot.id);
        let holder_labels = if !holder_is_long_job && !warned { g.holder_labels(core.slot.id) } else { Vec::new() };
        Ok(WaitSnapshot { holder_is_long_job, writer_blocking_shared, holder_labels, edge_gen: g.edge_gen })
    });
    if notify_readers {
        core.bump_seq_and_notify_all();
    }
    result
}

fn try_acquire_from_wait<G>(
    core: &SyncCore,
    opts: AcquireOptions,
    tid: ThreadId,
    thread_label: &Arc<str>,
    try_raw: &mut impl FnMut() -> RawTryResult<G>,
) -> FastAttempt<G> {
    let mut notify_readers = false;
    let attempt = with_graph(|g| match try_raw() {
        RawTryResult::Acquired(guard) => {
            let _ = g.cancel_wait(tid, core.slot.id, opts.mode);
            g.add_hold(core.slot.id, &core.name, tid, thread_label, opts.mode, opts.is_long_job);
            FastAttempt::Acquired(guard)
        }
        RawTryResult::WouldBlock => FastAttempt::WouldBlock,
        RawTryResult::Poisoned => {
            notify_readers = g.cancel_wait(tid, core.slot.id, opts.mode);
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
    tid: ThreadId,
    thread_label: &'a Arc<str>,
}

fn handle_timeout<G>(
    waiter: &WaiterCtx<'_>,
    writer_blocking_shared: bool,
    wait_started: Instant,
    now: Instant,
    try_raw: &mut impl FnMut() -> RawTryResult<G>,
) -> Result<G, LockError> {
    if !writer_blocking_shared {
        match try_acquire_from_wait(waiter.core, waiter.opts, waiter.tid, waiter.thread_label, try_raw) {
            FastAttempt::Acquired(guard) => return Ok(guard),
            FastAttempt::Err(err) => return Err(err),
            FastAttempt::WouldBlock => {}
        }
    }
    let notify_readers = with_graph(|g| g.cancel_wait(waiter.tid, waiter.core.slot.id, waiter.opts.mode));
    if notify_readers {
        waiter.core.bump_seq_and_notify_all();
    }
    Err(LockError::TimedOut { lock_name: waiter.core.name.clone(), wait_ms: duration_to_ms_u64(now.saturating_duration_since(wait_started)) })
}
