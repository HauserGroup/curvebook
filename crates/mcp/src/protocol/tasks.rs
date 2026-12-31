//! Optional `io.modelcontextprotocol/tasks` extension (MCP `2026-07-28`, SEP-2663).
//!
//! Provides opt-in asynchronous task execution for long-running headless `tools/call` operations
//! (`command_batch` without file-writing steps, `stats.*`, `fit.*`, `transform.*`, `analysis.*`) with bounded concurrency,
//! monotonic TTL expiration, cooperative `Arc<AtomicBool>` cancellation, and optimistic
//! generation-checked session commits so read-only stdio requests never block while a task runs.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use curvebook_doc::ErrorCode;
use curvebook_engine::Session;
use curvebook_engine::cmd::{CommandGroup, Effects, registry};
use curvebook_math::SafeClamp;
use curvebook_platform::sync::Mutex;
use serde_json::{Map, Value, json};

use super::{ERR_INTERNAL_ERROR, ERR_INVALID_PARAMS, ERR_SERVER_BUSY, EXT_TASKS, META_CLIENT_CAPABILITIES};
use crate::errors::{self, StructuredErrorPayload};
use crate::tools::{McpServerState, ToolCallError, ToolCallResult, call_tool_with_cancel};

/// Maximum number of simultaneously executing background MCP task worker threads.
pub const MAX_CONCURRENT_TASKS: usize = 4;

/// Maximum number of task records retained in memory (active + terminal) before evicting
/// the oldest expired or terminal entries.
pub const MAX_RETAINED_TASKS: usize = 64;

/// Maximum number of unpolled completed tasks allowed to retain a cloned `Box<Session>` in RAM.
pub const MAX_RETAINED_SESSIONS: usize = MAX_CONCURRENT_TASKS;

/// Default time-to-live for retained task state in milliseconds (5 minutes).
pub const DEFAULT_TASK_TTL_MS: u64 = 300_000;

/// Minimum allowed client-requested task TTL in milliseconds (1 second).
pub const MIN_TASK_TTL_MS: u64 = 1_000;

/// Maximum allowed client-requested task TTL in milliseconds (1 hour).
pub const MAX_TASK_TTL_MS: u64 = 3_600_000;

/// Suggested client polling interval returned on `CreateTaskResult` and active `tasks/get` replies.
pub const DEFAULT_POLL_INTERVAL_MS: u64 = 100;

/// Bounded wait applied when joining finished/cancelled async task worker threads during shutdown/drop.
pub(crate) const TASK_SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_secs(2);

/// Parsed client opt-in parameters for the `io.modelcontextprotocol/tasks` extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaskRequestOptions {
    pub(crate) ttl_ms: u64,
}

impl Default for TaskRequestOptions {
    fn default() -> Self {
        Self { ttl_ms: DEFAULT_TASK_TTL_MS }
    }
}

/// Lifecycle state of an MCP async task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatus {
    Working,
    Completed,
    Failed,
    Cancelled,
}

impl TaskStatus {
    /// Canonical MCP `2026-07-28` wire string for this task status.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Return `true` when this status is terminal (`completed`, `failed`, or `cancelled`).
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        !matches!(self, Self::Working)
    }
}

enum TaskOutcome {
    Working,
    Completed { result: ToolCallResult, updated_session: Option<Box<Session>>, sheet_inventory_changed: bool },
    Failed { message: String, error_payload: StructuredErrorPayload },
    Cancelled { message: String },
}

impl TaskOutcome {
    const fn status(&self) -> TaskStatus {
        match self {
            Self::Working => TaskStatus::Working,
            Self::Completed { .. } => TaskStatus::Completed,
            Self::Failed { .. } => TaskStatus::Failed,
            Self::Cancelled { .. } => TaskStatus::Cancelled,
        }
    }
}

struct TaskRecord {
    id: String,
    #[allow(dead_code)]
    created_at: Instant,
    completed_at: Option<Instant>,
    ttl: Duration,
    ttl_ms: u64,
    poll_interval_ms: u64,
    base_session_generation: u64,
    cancel_token: Arc<AtomicBool>,
    outcome: TaskOutcome,
}

impl TaskRecord {
    fn is_expired(&self, now: Instant) -> bool {
        self.outcome.status().is_terminal() && self.completed_at.is_some_and(|completed_at| now.saturating_duration_since(completed_at) >= self.ttl)
    }

    const fn has_retained_session(&self) -> bool {
        matches!(self.outcome, TaskOutcome::Completed { updated_session: Some(_), .. })
    }
}

fn conflict_failure_parts() -> (String, StructuredErrorPayload) {
    let message = String::from("project was modified while async task was running; re-run the task");
    let payload = StructuredErrorPayload::new(ErrorCode::Conflict, message.clone())
        .with_retryable(true)
        .with_remediation("Wait for in-flight async tasks to complete before mutating the project, then re-run the task.");
    (message, payload)
}

fn evicted_session_failure_outcome() -> TaskOutcome {
    let message = String::from("unpolled async task session was evicted to stay within memory limits; re-run the task");
    let payload = StructuredErrorPayload::new(ErrorCode::Conflict, message.clone())
        .with_retryable(true)
        .with_remediation("Poll completed async tasks via `tasks/get` before submitting additional tasks.");
    TaskOutcome::Failed { message, error_payload: payload }
}

#[cfg(test)]
struct TestWorkerStartGate {
    entered_tx: std::sync::mpsc::Sender<()>,
    release_rx: std::sync::mpsc::Receiver<()>,
}

struct TrackedWorkerHandle {
    done_rx: std::sync::mpsc::Receiver<()>,
    join: std::thread::JoinHandle<()>,
}

#[derive(Default)]
struct TaskRegistryInner {
    next_id: u64,
    latest_known_generation: u64,
    tasks: VecDeque<TaskRecord>,
    worker_handles: Vec<TrackedWorkerHandle>,
    #[cfg(test)]
    next_worker_gate: Option<TestWorkerStartGate>,
}

impl Drop for TaskRegistryInner {
    fn drop(&mut self) {
        let handles = std::mem::take(&mut self.worker_handles);
        let current = std::thread::current().id();
        for item in handles {
            if item.join.thread().id() != current && item.join.is_finished() {
                let _ = item.join.join();
            }
        }
    }
}

fn join_handles_safely(handles: Vec<std::thread::JoinHandle<()>>) {
    let current = std::thread::current().id();
    for handle in handles {
        if handle.thread().id() != current {
            let _ = handle.join();
        }
    }
}

impl TaskRegistryInner {
    fn take_finished_handles(&mut self) -> Vec<std::thread::JoinHandle<()>> {
        let mut finished = Vec::new();
        let mut idx = 0usize;
        while idx < self.worker_handles.len() {
            let is_done = self
                .worker_handles
                .get(idx)
                .is_some_and(|h| h.join.is_finished() || matches!(h.done_rx.try_recv(), Ok(()) | Err(std::sync::mpsc::TryRecvError::Disconnected)));
            if is_done {
                if let Some(tracked) = self.worker_handles.try_remove(idx) {
                    finished.push(tracked.join);
                }
            } else {
                idx += 1;
            }
        }
        finished
    }
    fn prune_expired(&mut self, now: Instant) {
        self.tasks.retain(|entry| !entry.is_expired(now));
    }

    fn prune_stale_sessions(&mut self, current_generation: u64) {
        self.latest_known_generation = current_generation;
        for entry in &mut self.tasks {
            if entry.base_session_generation != current_generation && entry.has_retained_session() {
                let (message, error_payload) = conflict_failure_parts();
                entry.outcome = TaskOutcome::Failed { message, error_payload };
            }
        }
    }

    fn enforce_retained_session_cap(&mut self) {
        let mut retained = self.tasks.iter().filter(|entry| entry.has_retained_session()).count();
        if retained <= MAX_RETAINED_SESSIONS {
            return;
        }
        for entry in &mut self.tasks {
            if retained <= MAX_RETAINED_SESSIONS {
                break;
            }
            if entry.has_retained_session() {
                entry.outcome = evicted_session_failure_outcome();
                retained -= 1;
            }
        }
    }

    fn active_count(&self) -> usize {
        self.tasks.iter().filter(|entry| entry.completed_at.is_none()).count()
    }

    fn evict_one_terminal(&mut self) -> bool {
        if let Some(pos) = self.tasks.iter().position(|entry| entry.completed_at.is_some()) {
            let _ = self.tasks.remove(pos);
            return true;
        }
        false
    }

    fn finish_task(&mut self, task_id: &str, outcome: TaskOutcome, finished_at: Instant) {
        let Some(entry) = self.tasks.iter_mut().find(|entry| entry.id == task_id) else {
            return;
        };
        if !entry.outcome.status().is_terminal() {
            entry.outcome = if entry.cancel_token.load(Ordering::Acquire) {
                TaskOutcome::Cancelled { message: String::from("task cancelled") }
            } else if matches!(outcome, TaskOutcome::Completed { updated_session: Some(_), .. })
                && self.latest_known_generation != entry.base_session_generation
            {
                let (message, error_payload) = conflict_failure_parts();
                TaskOutcome::Failed { message, error_payload }
            } else {
                outcome
            };
        } else {
            drop(outcome);
        }
        entry.completed_at = Some(finished_at);
        self.enforce_retained_session_cap();
    }
}

/// Thread-safe bounded registry of asynchronous MCP tasks owned by an [`McpServerState`].
#[derive(Clone)]
pub(crate) struct TaskRegistry {
    inner: Arc<Mutex<TaskRegistryInner>>,
}

impl Default for TaskRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskRegistry {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self { inner: Arc::new(Mutex::named("mcp.task_registry", TaskRegistryInner::default())) }
    }

    /// Number of background workers still running, including workers processing cancellation.
    #[must_use]
    pub(crate) fn active_count(&self) -> usize {
        self.inner.lock().map_or(0, |guard| guard.active_count())
    }

    /// Signal cooperative cancellation on every active (`working`) background task.
    pub(crate) fn cancel_all(&self) {
        let finished = if let Ok(mut guard) = self.inner.lock() {
            for entry in &guard.tasks {
                if !entry.outcome.status().is_terminal() {
                    entry.cancel_token.store(true, Ordering::Release);
                }
            }
            guard.take_finished_handles()
        } else {
            Vec::new()
        };
        join_handles_safely(finished);
    }

    /// Cancel all active tasks and join completed/cancelled worker threads within a bounded wait.
    pub(crate) fn shutdown_and_join(&self) {
        let _ = self.shutdown_and_join_with_timeout(TASK_SHUTDOWN_JOIN_TIMEOUT);
    }

    /// Cancel all active tasks and wait up to `max_wait` across remaining worker threads to join
    /// them cleanly. Returns the number of worker threads joined.
    pub(crate) fn shutdown_and_join_with_timeout(&self, max_wait: Duration) -> usize {
        let tracked = {
            let Ok(mut guard) = self.inner.lock() else {
                return 0;
            };
            for entry in &guard.tasks {
                if !entry.outcome.status().is_terminal() {
                    entry.cancel_token.store(true, Ordering::Release);
                }
            }
            std::mem::take(&mut guard.worker_handles)
        };
        let deadline = Instant::now() + max_wait;
        let current = std::thread::current().id();
        let mut joined = 0usize;
        let mut still_running = Vec::new();
        for item in tracked {
            if item.join.thread().id() == current {
                continue;
            }
            if item.join.is_finished() {
                let _ = item.join.join();
                joined = joined.saturating_add(1);
                continue;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let ready = if remaining.is_zero() {
                matches!(item.done_rx.try_recv(), Ok(()) | Err(std::sync::mpsc::TryRecvError::Disconnected))
            } else {
                matches!(item.done_rx.recv_timeout(remaining), Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected))
            };
            if ready {
                let _ = item.join.join();
                joined = joined.saturating_add(1);
            } else {
                still_running.push(item);
            }
        }
        if !still_running.is_empty()
            && let Ok(mut guard) = self.inner.lock()
        {
            guard.worker_handles.extend(still_running);
        }
        joined
    }

    #[cfg(test)]
    pub(crate) fn tracked_handle_count(&self) -> usize {
        self.inner.lock().map_or(0, |guard| guard.worker_handles.len())
    }

    /// Eagerly drop retained `updated_session` payloads from completed tasks whose
    /// `base_session_generation` no longer matches `current_generation`.
    pub(crate) fn prune_stale_sessions(&self, current_generation: u64) {
        let finished = if let Ok(mut guard) = self.inner.lock() {
            guard.prune_stale_sessions(current_generation);
            guard.take_finished_handles()
        } else {
            Vec::new()
        };
        join_handles_safely(finished);
    }

    /// Test-only synchronization hook: holds the next spawned task worker thread right before
    /// execution begins until the test releases it, eliminating timing races in `tasks/cancel`
    /// tests (`CB-1960`).
    #[cfg(test)]
    pub(crate) fn arm_next_worker_start_gate(&self) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        if let Ok(mut guard) = self.inner.lock() {
            guard.next_worker_gate = Some(TestWorkerStartGate { entered_tx, release_rx });
        }
        (entered_rx, release_tx)
    }

    /// Submit a headless task-eligible `tools/call` invocation onto a background worker thread,
    /// returning the immediate MCP `CreateTaskResult` JSON payload.
    pub(crate) fn submit_tool_task(
        &self,
        state: &McpServerState,
        tool_name: String,
        arguments: Value,
        options: TaskRequestOptions,
    ) -> Result<Value, (i64, String)> {
        let now = Instant::now();
        let ttl_ms = options.ttl_ms.clamp_or_lo(MIN_TASK_TTL_MS, MAX_TASK_TTL_MS);
        let ttl = Duration::from_millis(ttl_ms);
        let base_session_generation = state.session_mutation_generation();
        let before_hash = state.sheet_inventory_hash();
        let cancel_token = Arc::new(AtomicBool::new(false));

        let (task_id, pre_finished) = {
            let Ok(mut guard) = self.inner.lock() else {
                return Err((ERR_INTERNAL_ERROR, String::from("task registry lock unavailable")));
            };
            let finished = guard.take_finished_handles();
            guard.prune_expired(now);
            guard.prune_stale_sessions(base_session_generation);
            if guard.active_count() >= MAX_CONCURRENT_TASKS {
                drop(guard);
                join_handles_safely(finished);
                return Err((ERR_SERVER_BUSY, format!("server busy: maximum {MAX_CONCURRENT_TASKS} concurrent async tasks already running")));
            }
            while guard.tasks.len() >= MAX_RETAINED_TASKS {
                if !guard.evict_one_terminal() {
                    drop(guard);
                    join_handles_safely(finished);
                    return Err((ERR_SERVER_BUSY, format!("server busy: retained task limit ({MAX_RETAINED_TASKS}) reached")));
                }
            }
            guard.next_id = guard.next_id.saturating_add(1);
            let id = format!("task-{}", guard.next_id);
            guard.tasks.push_back(TaskRecord {
                id: id.clone(),
                created_at: now,
                completed_at: None,
                ttl,
                ttl_ms,
                poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
                base_session_generation,
                cancel_token: Arc::clone(&cancel_token),
                outcome: TaskOutcome::Working,
            });
            (id, finished)
        };
        join_handles_safely(pre_finished);

        #[cfg(test)]
        let test_gate = self.inner.lock().ok().and_then(|mut guard| guard.next_worker_gate.take());

        let worker_snapshot = state.snapshot_for_async_task();
        let registry_ref = Arc::clone(&self.inner);
        let worker_task_id = task_id.clone();
        let worker_cancel = Arc::clone(&cancel_token);
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(1);
        let spawn_res = std::thread::Builder::new().name(format!("mcp-{task_id}")).spawn(move || {
            let _done_guard = std::mem::DropGuard::new(done_tx, |tx| {
                let _ = tx.try_send(());
            });
            #[cfg(test)]
            if let Some(gate) = test_gate {
                let _ = gate.entered_tx.send(());
                let _ = gate.release_rx.recv_timeout(Duration::from_secs(5));
            }
            let outcome = if worker_cancel.load(Ordering::Acquire) {
                drop(worker_snapshot);
                TaskOutcome::Cancelled { message: String::from("task cancelled") }
            } else {
                let mut worker_state = worker_snapshot.into_state();
                let worker_initial_generation = worker_state.session_mutation_generation();
                match call_tool_with_cancel(&mut worker_state, &tool_name, arguments, Arc::clone(&worker_cancel)) {
                    Ok(result) => {
                        let reported_cancelled = result.is_error
                            && result.structured_content.as_ref().and_then(|sc| sc.get("code")).and_then(Value::as_str) == Some("cancelled");
                        if worker_cancel.load(Ordering::Acquire) || reported_cancelled {
                            TaskOutcome::Cancelled { message: String::from("task cancelled") }
                        } else {
                            let mutated = worker_state.session_mutation_generation() != worker_initial_generation;
                            let sheet_inventory_changed = mutated && worker_state.sheet_inventory_hash() != before_hash;
                            let updated_session = if mutated { Some(Box::new(worker_state.into_session())) } else { None };
                            TaskOutcome::Completed { result, updated_session, sheet_inventory_changed }
                        }
                    }
                    Err(ToolCallError::Execution(msg)) => {
                        if worker_cancel.load(Ordering::Acquire) {
                            TaskOutcome::Cancelled { message: String::from("task cancelled") }
                        } else {
                            let result = errors::result_from_error_message(msg);
                            let mutated = worker_state.session_mutation_generation() != worker_initial_generation;
                            let sheet_inventory_changed = mutated && worker_state.sheet_inventory_hash() != before_hash;
                            let updated_session = if mutated { Some(Box::new(worker_state.into_session())) } else { None };
                            TaskOutcome::Completed { result, updated_session, sheet_inventory_changed }
                        }
                    }
                    Err(ToolCallError::UnknownTool(unknown)) => {
                        let message = format!("unknown tool: {unknown}");
                        let payload = StructuredErrorPayload::new(ErrorCode::NotFound, message.clone());
                        TaskOutcome::Failed { message, error_payload: payload }
                    }
                    Err(ToolCallError::InvalidParams(msg)) => {
                        let payload = StructuredErrorPayload::new(ErrorCode::BadInput, msg.clone());
                        TaskOutcome::Failed { message: msg, error_payload: payload }
                    }
                }
            };

            let finished_at = Instant::now();
            if let Ok(mut guard) = registry_ref.lock() {
                guard.finish_task(&worker_task_id, outcome, finished_at);
            }
        });

        match spawn_res {
            Ok(join) => {
                let post_finished = if let Ok(mut guard) = self.inner.lock() {
                    guard.worker_handles.push(TrackedWorkerHandle { done_rx, join });
                    guard.take_finished_handles()
                } else {
                    Vec::new()
                };
                join_handles_safely(post_finished);
            }
            Err(err) => {
                if let Ok(mut guard) = self.inner.lock() {
                    guard.tasks.retain(|entry| entry.id != task_id);
                }
                return Err((ERR_INTERNAL_ERROR, format!("failed to spawn async task worker: {err}")));
            }
        }

        Ok(json!({
            "resultType": "task",
            "taskId": task_id,
            "status": TaskStatus::Working.as_str(),
            "ttlMs": ttl_ms,
            "pollIntervalMs": DEFAULT_POLL_INTERVAL_MS,
        }))
    }

    /// Single-sourced lookup, session-commit, and generation-conflict resolution shared by
    /// `tasks/get` and `tasks/result` (`CB-1364`).
    fn resolve_and_commit_task(&self, task_id: &str, state: &mut McpServerState) -> Result<ResolvedTaskState, (i64, String)> {
        enum PendingCommit {
            None,
            Install { session: Box<Session>, sheet_inventory_changed: bool },
        }

        let current_generation = state.session_mutation_generation();
        let now = Instant::now();
        let (resolved, commit, finished_handles) = {
            let Ok(mut guard) = self.inner.lock() else {
                return Err((ERR_INTERNAL_ERROR, String::from("task registry lock unavailable")));
            };
            let finished = guard.take_finished_handles();
            guard.prune_expired(now);
            let Some(entry) = guard.tasks.iter_mut().find(|entry| entry.id == task_id) else {
                drop(guard);
                join_handles_safely(finished);
                return Err((ERR_INVALID_PARAMS, format!("unknown or expired taskId: {task_id}")));
            };

            let mut conflict_failure: Option<(String, StructuredErrorPayload)> = None;
            let mut commit = PendingCommit::None;

            let state_snapshot = match &mut entry.outcome {
                TaskOutcome::Working => {
                    ResolvedTaskState::Working { id: entry.id.clone(), ttl_ms: entry.ttl_ms, poll_interval_ms: entry.poll_interval_ms }
                }
                TaskOutcome::Completed { result, updated_session, sheet_inventory_changed } => {
                    if let Some(session) = updated_session.take() {
                        if current_generation == entry.base_session_generation {
                            commit = PendingCommit::Install { session, sheet_inventory_changed: *sheet_inventory_changed };
                        } else {
                            conflict_failure = Some(conflict_failure_parts());
                        }
                    }
                    if let Some((ref message, ref payload)) = conflict_failure {
                        ResolvedTaskState::Failed { id: entry.id.clone(), message: message.clone(), error_payload: payload.clone() }
                    } else {
                        ResolvedTaskState::Completed { id: entry.id.clone(), result: result.clone().into_value() }
                    }
                }
                TaskOutcome::Cancelled { message } => ResolvedTaskState::Cancelled { id: entry.id.clone(), message: message.clone() },
                TaskOutcome::Failed { message, error_payload } => {
                    ResolvedTaskState::Failed { id: entry.id.clone(), message: message.clone(), error_payload: error_payload.clone() }
                }
            };

            if let Some((message, error_payload)) = conflict_failure {
                entry.outcome = TaskOutcome::Failed { message, error_payload };
            }

            (state_snapshot, commit, finished)
        };
        join_handles_safely(finished_handles);

        if let PendingCommit::Install { mut session, sheet_inventory_changed } = commit {
            // `CB-1667`: preserve any save-file path/fingerprint recorded on the active session
            // while this task ran or waited to be collected (keeping `dirty = true` because the
            // task's document mutations were not part of that earlier save).
            let cur_path = state.session().file_path().map(std::path::Path::to_path_buf);
            let cur_fp = state.session().file_fingerprint().cloned();
            if session.file_path() != cur_path.as_deref() || session.file_fingerprint() != cur_fp.as_ref() {
                session.set_file_path_with_fingerprint(cur_path, cur_fp, false);
            }
            state.install_session(*session);
            if sheet_inventory_changed {
                state.queue_resources_list_changed();
            }
        }

        Ok(resolved)
    }

    /// Inspect a task via `tasks/get`, committing its updated headless [`Session`] on the first
    /// `completed` poll when the server's session generation is still unchanged.
    pub(crate) fn get_task(&self, task_id: &str, state: &mut McpServerState) -> Result<Value, (i64, String)> {
        let resolved = self.resolve_and_commit_task(task_id, state)?;
        Ok(match resolved {
            ResolvedTaskState::Working { id, ttl_ms, poll_interval_ms } => json!({
                "taskId": id,
                "status": TaskStatus::Working.as_str(),
                "ttlMs": ttl_ms,
                "pollIntervalMs": poll_interval_ms,
            }),
            ResolvedTaskState::Completed { id, result } => json!({
                "taskId": id,
                "status": TaskStatus::Completed.as_str(),
                "result": result,
            }),
            ResolvedTaskState::Cancelled { id, message } => json!({
                "taskId": id,
                "status": TaskStatus::Cancelled.as_str(),
                "statusMessage": message,
            }),
            ResolvedTaskState::Failed { id, message, error_payload } => json!({
                "taskId": id,
                "status": TaskStatus::Failed.as_str(),
                "statusMessage": message,
                "error": error_payload.to_value(),
            }),
        })
    }

    /// Cooperatively cancel a task via `tasks/cancel`, returning an empty acknowledgement `{}`.
    pub(crate) fn cancel_task(&self, task_id: &str) -> Result<Value, (i64, String)> {
        let now = Instant::now();
        let (res, finished) = {
            let Ok(mut guard) = self.inner.lock() else {
                return Err((ERR_INTERNAL_ERROR, String::from("task registry lock unavailable")));
            };
            let finished = guard.take_finished_handles();
            guard.prune_expired(now);
            let res = match guard.tasks.iter_mut().find(|entry| entry.id == task_id) {
                None => Err((ERR_INVALID_PARAMS, format!("unknown or expired taskId: {task_id}"))),
                Some(entry) if entry.outcome.status().is_terminal() => {
                    Err((ERR_INVALID_PARAMS, format!("cannot cancel taskId {task_id}: task is already {}", entry.outcome.status().as_str())))
                }
                Some(entry) => {
                    entry.cancel_token.store(true, Ordering::Release);
                    entry.outcome = TaskOutcome::Cancelled { message: String::from("task cancelled") };
                    Ok(json!({}))
                }
            };
            (res, finished)
        };
        join_handles_safely(finished);
        res
    }

    /// List active and retained terminal tasks via `tasks/list`.
    pub(crate) fn list_tasks(&self) -> Result<Value, (i64, String)> {
        let now = Instant::now();
        let (tasks, finished) = {
            let Ok(mut guard) = self.inner.lock() else {
                return Err((ERR_INTERNAL_ERROR, String::from("task registry lock unavailable")));
            };
            let finished = guard.take_finished_handles();
            guard.prune_expired(now);
            let tasks: Vec<Value> = guard
                .tasks
                .iter()
                .map(|entry| match &entry.outcome {
                    TaskOutcome::Working => json!({
                        "taskId": entry.id,
                        "status": TaskStatus::Working.as_str(),
                        "ttlMs": entry.ttl_ms,
                        "pollIntervalMs": entry.poll_interval_ms,
                    }),
                    TaskOutcome::Completed { .. } => json!({
                        "taskId": entry.id,
                        "status": TaskStatus::Completed.as_str(),
                        "ttlMs": entry.ttl_ms,
                    }),
                    TaskOutcome::Cancelled { message } => json!({
                        "taskId": entry.id,
                        "status": TaskStatus::Cancelled.as_str(),
                        "statusMessage": message,
                        "ttlMs": entry.ttl_ms,
                    }),
                    TaskOutcome::Failed { message, .. } => json!({
                        "taskId": entry.id,
                        "status": TaskStatus::Failed.as_str(),
                        "statusMessage": message,
                        "ttlMs": entry.ttl_ms,
                    }),
                })
                .collect();
            (tasks, finished)
        };
        join_handles_safely(finished);
        Ok(json!({ "tasks": tasks }))
    }

    /// Return the underlying tool result payload for a completed task via `tasks/result`,
    /// committing its updated headless [`Session`] if it has not been committed yet (`CB-1364`).
    pub(crate) fn get_task_result(&self, task_id: &str, state: &mut McpServerState) -> Result<Value, (i64, String, Option<Value>)> {
        let resolved = self.resolve_and_commit_task(task_id, state).map_err(|(code, msg)| (code, msg, None))?;
        match resolved {
            ResolvedTaskState::Working { .. } => {
                Err((ERR_INVALID_PARAMS, format!("taskId {task_id} is still working; poll tasks/get until completed"), None))
            }
            ResolvedTaskState::Completed { result, .. } => Ok(result),
            ResolvedTaskState::Cancelled { message, .. } => Err((ERR_INVALID_PARAMS, format!("taskId {task_id} was cancelled: {message}"), None)),
            ResolvedTaskState::Failed { message, error_payload, .. } => Err((ERR_INTERNAL_ERROR, message, Some(error_payload.to_value()))),
        }
    }
}

enum ResolvedTaskState {
    Working { id: String, ttl_ms: u64, poll_interval_ms: u64 },
    Completed { id: String, result: Value },
    Cancelled { id: String, message: String },
    Failed { id: String, message: String, error_payload: StructuredErrorPayload },
}

/// Detect whether a `tools/call` request opted into the `io.modelcontextprotocol/tasks` extension
/// via `_meta["io.modelcontextprotocol/clientCapabilities"]["extensions"]["io.modelcontextprotocol/tasks"]`
/// or an explicit `params.task` object.
pub(crate) fn extract_task_opt_in(map: &Map<String, Value>) -> Result<Option<TaskRequestOptions>, &'static str> {
    let mut opted_in = false;
    let mut ttl_ms = DEFAULT_TASK_TTL_MS;

    if let Some(meta_val) = map.get("_meta")
        && let Some(meta) = meta_val.as_object()
        && let Some(caps_val) = meta.get(META_CLIENT_CAPABILITIES)
    {
        let Some(caps) = caps_val.as_object() else {
            return Err("tools/call \"_meta.io.modelcontextprotocol/clientCapabilities\" must be an object");
        };
        if let Some(exts_val) = caps.get("extensions") {
            let Some(exts) = exts_val.as_object() else {
                return Err("tools/call clientCapabilities \"extensions\" must be an object");
            };
            if let Some(task_ext_val) = exts.get(EXT_TASKS) {
                let Some(task_ext) = task_ext_val.as_object() else {
                    return Err("tools/call extension \"io.modelcontextprotocol/tasks\" must be an object");
                };
                opted_in = true;
                if let Some(parsed_ttl) = parse_optional_ttl_ms(task_ext)? {
                    ttl_ms = parsed_ttl;
                }
            }
        }
    }

    if let Some(task_val) = map.get("task")
        && !task_val.is_null()
    {
        let Some(task_obj) = task_val.as_object() else {
            return Err("tools/call \"task\" must be an object");
        };
        opted_in = true;
        if let Some(parsed_ttl) = parse_optional_ttl_ms(task_obj)? {
            ttl_ms = parsed_ttl;
        }
    }

    if opted_in { Ok(Some(TaskRequestOptions { ttl_ms })) } else { Ok(None) }
}

fn parse_optional_ttl_ms(obj: &Map<String, Value>) -> Result<Option<u64>, &'static str> {
    let Some(raw) = obj.get("ttlMs").or_else(|| obj.get("ttl")) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(val) = raw.as_u64() else {
        return Err("task \"ttlMs\" / \"ttl\" must be a non-negative integer");
    };
    Ok(Some(val.clamp_or_lo(MIN_TASK_TTL_MS, MAX_TASK_TTL_MS)))
}

/// Return `true` when `tool_name` (and its `arguments`) represents a potentially long-running
/// analysis, curve-fit, transform, or batch operation eligible for async task execution.
pub(crate) fn is_task_eligible_tool(tool_name: &str, arguments: &Value) -> bool {
    match crate::tools::canonical_core_tool_name(tool_name) {
        "run_command_batch" => is_task_eligible_batch(arguments),
        "run_command" => arguments.get("command_id").and_then(Value::as_str).map(str::trim).is_some_and(is_task_eligible_command_id),
        _ => crate::toolsets::find_command_spec_by_tool_name(tool_name).is_some_and(|spec| is_task_eligible_command_id(spec.id)),
    }
}

/// A `command_batch` runs as an async task only when every step is a registered engine command
/// with no filesystem write or subprocess effect.
///
/// The task model can discard a conflicting or cancelled run's session, so in-memory steps
/// (`sheet.createData`, `stats.run`, ...) are safe in the background. It cannot undo a file the
/// worker already wrote, so a batch with a `project.save` / `export.*` / `table.exportCsv` step,
/// or a step it cannot classify, runs synchronously instead (`CB-1112`). Malformed batches are not
/// task-eligible either, so the synchronous path reports their validation errors.
fn is_task_eligible_batch(arguments: &Value) -> bool {
    let Ok(parsed) = serde_json::from_value::<crate::tools::CommandBatchArgs>(arguments.clone()) else {
        return false;
    };
    let _ = parsed.atomic;
    if parsed.commands.len() > crate::tools::MAX_BATCH_COMMANDS {
        return false;
    }
    parsed.commands.into_iter().all(|step| {
        if !step.is_object() {
            return false;
        }
        let Ok(item_args) = serde_json::from_value::<crate::tools::CommandRunArgs>(step) else {
            return false;
        };
        if !matches!(item_args.params, None | Some(Value::Null | Value::Object(_))) {
            return false;
        }
        let id = item_args.command_id.trim();
        !id.is_empty() && registry().get(id).is_some_and(|spec| !has_irreversible_side_effect(spec.effects))
    })
}

/// Whether a command's effects reach outside the session, where a cancelled or conflicting task
/// cannot roll them back.
const fn has_irreversible_side_effect(effects: Effects) -> bool {
    effects.intersects(Effects::WRITES_FILESYSTEM.with(Effects::LAUNCHES_PROCESS))
}

fn is_task_eligible_command_id(command_id: &str) -> bool {
    let Some(spec) = registry().get(command_id) else {
        return false;
    };
    if has_irreversible_side_effect(spec.effects) {
        return false;
    }
    matches!(command_id, "analysis.add" | "project.recalculate") || matches!(spec.group, CommandGroup::Analysis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_record_ttl_is_measured_from_completed_at_not_created_at() {
        let base = Instant::now();
        let ttl = Duration::from_secs(1);
        let completed_at = base + Duration::from_secs(5);
        let record = TaskRecord {
            id: String::from("task-1"),
            created_at: base,
            completed_at: Some(completed_at),
            ttl,
            ttl_ms: 1_000,
            poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
            base_session_generation: 0,
            cancel_token: Arc::new(AtomicBool::new(false)),
            outcome: TaskOutcome::Cancelled { message: String::from("done") },
        };
        assert!(!record.is_expired(completed_at + Duration::from_millis(500)), "must not expire immediately after completing past created_at + ttl");
        assert!(record.is_expired(completed_at + Duration::from_millis(1_000)), "must expire once ttl elapses after completed_at");
    }

    #[test]
    fn cancelled_task_holds_its_worker_slot_until_worker_completion() {
        let mut state = McpServerState::new();
        let registry = state.task_registry();
        let now = Instant::now();
        {
            // Hold the registry at full capacity without depending on worker timing.
            let mut inner = registry.inner.lock().expect("registry lock");
            for idx in 1..=MAX_CONCURRENT_TASKS {
                inner.tasks.push_back(TaskRecord {
                    id: format!("task-{idx}"),
                    created_at: now,
                    completed_at: None,
                    ttl: Duration::from_millis(MIN_TASK_TTL_MS),
                    ttl_ms: MIN_TASK_TTL_MS,
                    poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
                    base_session_generation: 0,
                    cancel_token: Arc::new(AtomicBool::new(false)),
                    outcome: TaskOutcome::Working,
                });
            }
        }

        registry.cancel_task("task-1").expect("cancel working task");
        assert_eq!(registry.get_task("task-1", &mut state).unwrap()["status"], "cancelled");
        let busy = registry.submit_tool_task(&state, String::from("command_batch"), json!({ "commands": [] }), TaskRequestOptions::default());
        assert_eq!(busy.expect_err("worker slot is still held").0, ERR_SERVER_BUSY);

        let mut inner = registry.inner.lock().expect("registry lock");
        inner.prune_expired(now + Duration::from_secs(60));
        assert!(!inner.evict_one_terminal(), "a cancelled task can still have a live worker");
        inner.finish_task("task-1", evicted_session_failure_outcome(), now + Duration::from_secs(60));
        assert_eq!(inner.active_count(), MAX_CONCURRENT_TASKS - 1);
        assert!(inner.evict_one_terminal(), "the finished worker's record can be evicted");
    }

    #[test]
    fn is_task_eligible_batch_rejects_malformed_shapes_and_oversized_batches() {
        assert!(is_task_eligible_batch(&json!({
            "atomic": true,
            "commands": [{ "command_id": "sheet.createData", "params": { "title": "A" } }]
        })));
        // Unknown top-level key
        assert!(!is_task_eligible_batch(&json!({
            "commands": [{ "command_id": "sheet.createData" }],
            "extra": 1
        })));
        // Non-bool `atomic`
        assert!(!is_task_eligible_batch(&json!({
            "atomic": "yes",
            "commands": [{ "command_id": "sheet.createData" }]
        })));
        // Unknown step key
        assert!(!is_task_eligible_batch(&json!({
            "commands": [{ "command_id": "sheet.createData", "bogus": true }]
        })));
        // Non-object `params`
        assert!(!is_task_eligible_batch(&json!({
            "commands": [{ "command_id": "sheet.createData", "params": [1, 2, 3] }]
        })));
        // Exceeds MAX_BATCH_COMMANDS
        let oversized: Vec<Value> = (0..=crate::tools::MAX_BATCH_COMMANDS).map(|_| json!({ "command_id": "sheet.createData" })).collect();
        assert!(!is_task_eligible_batch(&json!({ "commands": oversized })));
    }

    #[test]
    fn get_task_result_returns_typed_conflict_payload_on_session_divergence() {
        let mut state = McpServerState::new();
        let registry = state.task_registry();
        let now = Instant::now();
        {
            let mut inner = registry.inner.lock().expect("registry lock");
            inner.tasks.push_back(TaskRecord {
                id: String::from("task-conflict"),
                created_at: now,
                completed_at: Some(now),
                ttl: Duration::from_secs(60),
                ttl_ms: 60_000,
                poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
                base_session_generation: 0,
                cancel_token: Arc::new(AtomicBool::new(false)),
                outcome: TaskOutcome::Completed {
                    result: crate::tools::ToolCallResult::ok_json(&json!({ "ok": true })).expect("tool result"),
                    updated_session: Some(Box::new(Session::new())),
                    sheet_inventory_changed: false,
                },
            });
        }
        // Advance session mutation generation to trigger a conflict on commit.
        state.install_session(Session::new());

        let (code, msg, data) = registry.get_task_result("task-conflict", &mut state).expect_err("diverged commit must fail");
        assert_eq!(code, ERR_INTERNAL_ERROR);
        assert!(msg.contains("modified"), "unexpected conflict message: {msg}");
        let payload = data.expect("CB-1364: tasks/result must include structured conflict error payload");
        assert_eq!(payload["code"], "conflict");
        assert_eq!(payload["retryable"], true);
    }
}
