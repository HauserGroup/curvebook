//! Optional `io.modelcontextprotocol/tasks` extension (MCP `2026-07-28`, SEP-2663).
//!
//! Provides opt-in asynchronous task execution for long-running headless `tools/call` operations
//! (`command_batch`, `stats.*`, `fit.*`, `transform.*`, `analysis.*`) with bounded concurrency,
//! monotonic TTL expiration, cooperative `Arc<AtomicBool>` cancellation, and optimistic
//! generation-checked session commits so read-only stdio requests never block while a task runs.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use curvebook_doc::ErrorCode;
use curvebook_engine::Session;
use curvebook_engine::cmd::{CommandGroup, registry};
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

/// Default time-to-live for retained task state in milliseconds (5 minutes).
pub const DEFAULT_TASK_TTL_MS: u64 = 300_000;

/// Minimum allowed client-requested task TTL in milliseconds (1 second).
pub const MIN_TASK_TTL_MS: u64 = 1_000;

/// Maximum allowed client-requested task TTL in milliseconds (1 hour).
pub const MAX_TASK_TTL_MS: u64 = 3_600_000;

/// Suggested client polling interval returned on `CreateTaskResult` and active `tasks/get` replies.
pub const DEFAULT_POLL_INTERVAL_MS: u64 = 100;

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
    created_at: Instant,
    ttl: Duration,
    ttl_ms: u64,
    poll_interval_ms: u64,
    base_session_generation: u64,
    cancel_token: Arc<AtomicBool>,
    outcome: TaskOutcome,
}

impl TaskRecord {
    fn is_expired(&self, now: Instant) -> bool {
        self.outcome.status().is_terminal() && now.saturating_duration_since(self.created_at) >= self.ttl
    }
}

#[derive(Default)]
struct TaskRegistryInner {
    next_id: u64,
    tasks: VecDeque<TaskRecord>,
}

impl TaskRegistryInner {
    fn prune_expired(&mut self, now: Instant) {
        self.tasks.retain(|entry| !entry.is_expired(now));
    }

    fn active_count(&self) -> usize {
        self.tasks.iter().filter(|entry| !entry.outcome.status().is_terminal()).count()
    }

    fn evict_one_terminal(&mut self) -> bool {
        if let Some(pos) = self.tasks.iter().position(|entry| entry.outcome.status().is_terminal()) {
            let _ = self.tasks.remove(pos);
            return true;
        }
        false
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

    /// Number of currently running (`working`) background tasks.
    #[must_use]
    pub(crate) fn active_count(&self) -> usize {
        self.inner.lock().map_or(0, |guard| guard.active_count())
    }

    /// Signal cooperative cancellation on every active (`working`) background task.
    pub(crate) fn cancel_all(&self) {
        if let Ok(guard) = self.inner.lock() {
            for entry in &guard.tasks {
                if !entry.outcome.status().is_terminal() {
                    entry.cancel_token.store(true, Ordering::Release);
                }
            }
        }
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
        let worker_snapshot = state.snapshot_for_async_task();
        let cancel_token = Arc::new(AtomicBool::new(false));

        let task_id = {
            let Ok(mut guard) = self.inner.lock() else {
                return Err((ERR_INTERNAL_ERROR, String::from("task registry lock unavailable")));
            };
            guard.prune_expired(now);
            if guard.active_count() >= MAX_CONCURRENT_TASKS {
                return Err((ERR_SERVER_BUSY, format!("server busy: maximum {MAX_CONCURRENT_TASKS} concurrent async tasks already running")));
            }
            while guard.tasks.len() >= MAX_RETAINED_TASKS {
                if !guard.evict_one_terminal() {
                    return Err((ERR_SERVER_BUSY, format!("server busy: retained task limit ({MAX_RETAINED_TASKS}) reached")));
                }
            }
            guard.next_id = guard.next_id.saturating_add(1);
            let id = format!("task-{}", guard.next_id);
            guard.tasks.push_back(TaskRecord {
                id: id.clone(),
                created_at: now,
                ttl,
                ttl_ms,
                poll_interval_ms: DEFAULT_POLL_INTERVAL_MS,
                base_session_generation,
                cancel_token: Arc::clone(&cancel_token),
                outcome: TaskOutcome::Working,
            });
            id
        };

        let registry_ref = Arc::clone(&self.inner);
        let worker_task_id = task_id.clone();
        let worker_cancel = Arc::clone(&cancel_token);
        let spawn_res = std::thread::Builder::new().name(format!("mcp-{task_id}")).spawn(move || {
            let mut worker_state = worker_snapshot.into_state();
            let outcome = if worker_cancel.load(Ordering::Acquire) {
                TaskOutcome::Cancelled { message: String::from("task cancelled") }
            } else {
                match call_tool_with_cancel(&mut worker_state, &tool_name, arguments, Arc::clone(&worker_cancel)) {
                    Ok(result) => {
                        let reported_cancelled = result.is_error
                            && result.structured_content.as_ref().and_then(|sc| sc.get("code")).and_then(Value::as_str) == Some("cancelled");
                        if worker_cancel.load(Ordering::Acquire) || reported_cancelled {
                            TaskOutcome::Cancelled { message: String::from("task cancelled") }
                        } else {
                            let sheet_inventory_changed = worker_state.sheet_inventory_hash() != before_hash;
                            TaskOutcome::Completed { result, updated_session: Some(Box::new(worker_state.into_session())), sheet_inventory_changed }
                        }
                    }
                    Err(ToolCallError::Execution(msg)) => {
                        if worker_cancel.load(Ordering::Acquire) {
                            TaskOutcome::Cancelled { message: String::from("task cancelled") }
                        } else {
                            let result = errors::result_from_error_message(msg);
                            let sheet_inventory_changed = worker_state.sheet_inventory_hash() != before_hash;
                            TaskOutcome::Completed { result, updated_session: Some(Box::new(worker_state.into_session())), sheet_inventory_changed }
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

            if let Ok(mut guard) = registry_ref.lock()
                && let Some(entry) = guard.tasks.iter_mut().find(|entry| entry.id == worker_task_id)
            {
                entry.outcome = outcome;
            }
        });

        if let Err(err) = spawn_res {
            if let Ok(mut guard) = self.inner.lock() {
                guard.tasks.retain(|entry| entry.id != task_id);
            }
            return Err((ERR_INTERNAL_ERROR, format!("failed to spawn async task worker: {err}")));
        }

        Ok(json!({
            "resultType": "task",
            "taskId": task_id,
            "status": TaskStatus::Working.as_str(),
            "ttlMs": ttl_ms,
            "pollIntervalMs": DEFAULT_POLL_INTERVAL_MS,
        }))
    }

    /// Inspect a task via `tasks/get`, committing its updated headless [`Session`] on the first
    /// `completed` poll when the server's session generation is still unchanged.
    pub(crate) fn get_task(&self, task_id: &str, state: &mut McpServerState) -> Result<Value, (i64, String)> {
        enum PendingCommit {
            None,
            Install { session: Box<Session>, sheet_inventory_changed: bool },
        }

        let current_generation = state.session_mutation_generation();
        let now = Instant::now();
        let (response, commit) = {
            let Ok(mut guard) = self.inner.lock() else {
                return Err((ERR_INTERNAL_ERROR, String::from("task registry lock unavailable")));
            };
            guard.prune_expired(now);
            let Some(entry) = guard.tasks.iter_mut().find(|entry| entry.id == task_id) else {
                return Err((ERR_INVALID_PARAMS, format!("unknown or expired taskId: {task_id}")));
            };

            let mut conflict_failure: Option<(String, StructuredErrorPayload)> = None;
            let mut commit = PendingCommit::None;

            let resp = match &mut entry.outcome {
                TaskOutcome::Working => json!({
                    "taskId": entry.id,
                    "status": TaskStatus::Working.as_str(),
                    "ttlMs": entry.ttl_ms,
                    "pollIntervalMs": entry.poll_interval_ms,
                }),
                TaskOutcome::Completed { result, updated_session, sheet_inventory_changed } => {
                    if let Some(session) = updated_session.take() {
                        if current_generation == entry.base_session_generation {
                            commit = PendingCommit::Install { session, sheet_inventory_changed: *sheet_inventory_changed };
                        } else {
                            let message = String::from("project was modified while async task was running; re-run the task");
                            let payload = StructuredErrorPayload::new(ErrorCode::Conflict, message.clone())
                                .with_retryable(true)
                                .with_remediation("Wait for in-flight async tasks to complete before mutating the project, then re-run the task.");
                            conflict_failure = Some((message, payload));
                        }
                    }
                    if let Some((ref message, ref payload)) = conflict_failure {
                        json!({
                            "taskId": entry.id,
                            "status": TaskStatus::Failed.as_str(),
                            "statusMessage": message,
                            "error": payload.to_value(),
                        })
                    } else {
                        json!({
                            "taskId": entry.id,
                            "status": TaskStatus::Completed.as_str(),
                            "result": result.clone().into_value(),
                        })
                    }
                }
                TaskOutcome::Cancelled { message } => json!({
                    "taskId": entry.id,
                    "status": TaskStatus::Cancelled.as_str(),
                    "statusMessage": message,
                }),
                TaskOutcome::Failed { message, error_payload } => json!({
                    "taskId": entry.id,
                    "status": TaskStatus::Failed.as_str(),
                    "statusMessage": message,
                    "error": error_payload.to_value(),
                }),
            };

            if let Some((message, error_payload)) = conflict_failure {
                entry.outcome = TaskOutcome::Failed { message, error_payload };
            }

            (resp, commit)
        };

        if let PendingCommit::Install { session, sheet_inventory_changed } = commit {
            state.install_session(*session);
            if sheet_inventory_changed {
                state.queue_resources_list_changed();
            }
        }

        Ok(response)
    }

    /// Cooperatively cancel a task via `tasks/cancel`, returning an empty acknowledgement `{}`.
    pub(crate) fn cancel_task(&self, task_id: &str) -> Result<Value, (i64, String)> {
        let now = Instant::now();
        let Ok(mut guard) = self.inner.lock() else {
            return Err((ERR_INTERNAL_ERROR, String::from("task registry lock unavailable")));
        };
        guard.prune_expired(now);
        let Some(entry) = guard.tasks.iter().find(|entry| entry.id == task_id) else {
            return Err((ERR_INVALID_PARAMS, format!("unknown or expired taskId: {task_id}")));
        };
        entry.cancel_token.store(true, Ordering::Release);
        Ok(json!({}))
    }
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
    match tool_name {
        "command_batch" => true,
        "command_run" => arguments.get("command_id").and_then(Value::as_str).map(str::trim).is_some_and(is_task_eligible_command_id),
        _ => crate::toolsets::find_command_spec_by_tool_name(tool_name).is_some_and(|spec| is_task_eligible_command_id(spec.id)),
    }
}

fn is_task_eligible_command_id(command_id: &str) -> bool {
    if matches!(command_id, "analysis.add" | "analysis.recompute" | "analysis.recomputeAll" | "project.recompute") {
        return true;
    }
    registry().get(command_id).is_some_and(|spec| matches!(spec.group, CommandGroup::Analysis))
}
