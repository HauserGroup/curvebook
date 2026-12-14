//! MCP tool schemas, server state management, live desktop `--control` attach client,
//! and command dispatch with `Caller::Mcp` + `run_guarded`.

mod batch;
mod catalog;
mod dispatch;
pub(crate) mod inspect;
mod live_control;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::ErrorCode;
use curvebook_engine::cmd::CommandGroup;
use curvebook_engine::services::{BoundedVecWriter, serialized_json_len_bounded};
use curvebook_engine::{EngineError, ExternalPathPolicy, Session};
use curvebook_platform::sync::{LockError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use curvebook_platform::{PlatformError, WorkdirGuard};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::errors::{self, StructuredErrorPayload};
use crate::toolsets::ToolAnnotations;

pub use catalog::{list_tools, list_tools_for_state};
#[cfg(test)]
use dispatch::run_guarded_tool;
pub use dispatch::{call_tool, call_tool_with_cancel};
pub use live_control::GuiSessionHost;
pub(crate) use live_control::{MAX_CONTROL_RESPONSE_BYTES, dispatch_gui_backend};

pub(super) const MAX_BATCH_COMMANDS: usize = 1_000;
const MAX_PRE_CANCELLED_IDS: usize = 256;

/// Maximum wire-serialized byte size permitted for a single [`ToolCallResult`] payload
/// (leaving 64 KiB headroom below [`crate::protocol::MAX_RESPONSE_BYTES`] (`16 MiB`) for
/// JSON-RPC envelope framing and request IDs).
pub(crate) const MAX_TOOL_RESULT_WIRE_BYTES: usize = crate::protocol::MAX_RESPONSE_BYTES - 64 * 1024;

#[derive(Default)]
struct CancellationInner {
    active: HashMap<String, Arc<AtomicBool>>,
    pre_cancelled: VecDeque<String>,
}

/// Thread-safe registry mapping JSON-RPC request IDs to cooperative [`AtomicBool`] cancellation tokens.
#[derive(Clone)]
pub struct CancellationRegistry {
    inner: Arc<RwLock<CancellationInner>>,
}

impl Default for CancellationRegistry {
    fn default() -> Self {
        Self { inner: Arc::new(RwLock::named("mcp.cancellation_registry", CancellationInner::default())) }
    }
}

impl fmt::Debug for CancellationRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.read_inner() {
            Ok(guard) => f
                .debug_struct("CancellationRegistry")
                .field("active_count", &guard.active.len())
                .field("pre_cancelled_count", &guard.pre_cancelled.len())
                .finish(),
            Err(err) => f.debug_struct("CancellationRegistry").field("lock_error", &err.to_string()).finish(),
        }
    }
}

pub(crate) struct ActiveRequestCancelGuard {
    registry: CancellationRegistry,
    key: String,
}

impl Drop for ActiveRequestCancelGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.registry.write_inner() {
            guard.active.remove(&self.key);
        }
    }
}

fn canonical_request_id_key(id: &Value) -> Option<String> {
    match id {
        Value::String(s) if !s.is_empty() => Some(format!("s:{s}")),
        Value::Number(n) => Some(format!("n:{n}")),
        _ => None,
    }
}

impl CancellationRegistry {
    /// Construct an empty [`CancellationRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn read_inner(&self) -> Result<RwLockReadGuard<'_, CancellationInner>, LockError> {
        self.inner.read_or_recover()
    }

    fn write_inner(&self) -> Result<RwLockWriteGuard<'_, CancellationInner>, LockError> {
        self.inner.write_or_recover()
    }

    /// Signal cooperative cancellation for `request_id`.
    ///
    /// Returns `true` if an actively executing request matched `request_id` and had its token set.
    /// If no active request currently matches a valid string/number `request_id`, records a bounded
    /// pre-cancellation marker so an immediately queued request (e.g. later in a JSON-RPC batch)
    /// starts pre-cancelled.
    pub fn cancel(&self, request_id: &Value) -> bool {
        let Some(key) = canonical_request_id_key(request_id) else {
            return false;
        };
        let Ok(mut guard) = self.write_inner() else {
            return false;
        };
        if let Some(token) = guard.active.get(&key) {
            token.store(true, Ordering::Release);
            return true;
        }
        if !guard.pre_cancelled.iter().any(|existing| existing == &key) {
            if guard.pre_cancelled.len() >= MAX_PRE_CANCELLED_IDS {
                let _ = guard.pre_cancelled.pop_front();
            }
            guard.pre_cancelled.push_back(key);
        }
        false
    }

    /// Return `true` when `request_id` is currently active and its cancel flag has been signalled.
    #[must_use]
    pub fn is_cancelled(&self, request_id: &Value) -> bool {
        let Some(key) = canonical_request_id_key(request_id) else {
            return false;
        };
        self.read_inner().ok().and_then(|guard| guard.active.get(&key).map(|tok| tok.load(Ordering::Acquire))).unwrap_or(false)
    }

    /// Number of currently registered in-flight requests.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.read_inner().map_or(0, |guard| guard.active.len())
    }

    pub(crate) fn begin_request(&self, request_id: &Value) -> (Arc<AtomicBool>, Option<ActiveRequestCancelGuard>) {
        let Some(key) = canonical_request_id_key(request_id) else {
            return (Arc::new(AtomicBool::new(false)), None);
        };
        let Ok(mut guard) = self.write_inner() else {
            return (Arc::new(AtomicBool::new(false)), None);
        };
        let was_pre_cancelled = if let Some(pos) = guard.pre_cancelled.iter().position(|item| item == &key) {
            let _ = guard.pre_cancelled.remove(pos);
            true
        } else {
            false
        };
        let token = Arc::new(AtomicBool::new(was_pre_cancelled));
        guard.active.insert(key.clone(), Arc::clone(&token));
        drop(guard);
        (token, Some(ActiveRequestCancelGuard { registry: self.clone(), key }))
    }
}

type LiveControlHandler = Box<dyn FnMut(&str, Value) -> Result<Value, String> + Send>;
type NotificationSink = Box<dyn FnMut(Value) + Send>;

/// RFC 5424 syslog severity levels supported by MCP `logging/setLevel` and `notifications/message`.
///
/// Ordered from lowest severity (`Debug`) to highest severity (`Emergency`) so `level >= min_level`
/// filters messages at or above the configured threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpLogLevel {
    Debug,
    Info,
    Notice,
    Warning,
    Error,
    Critical,
    Alert,
    Emergency,
}

impl McpLogLevel {
    /// Parse an RFC 5424 MCP logging level name (case-insensitive).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "notice" => Some(Self::Notice),
            "warning" => Some(Self::Warning),
            "error" => Some(Self::Error),
            "critical" => Some(Self::Critical),
            "alert" => Some(Self::Alert),
            "emergency" => Some(Self::Emergency),
            _ => None,
        }
    }

    /// Canonical lowercase MCP wire name for this severity level.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Notice => "notice",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Critical => "critical",
            Self::Alert => "alert",
            Self::Emergency => "emergency",
        }
    }
}

/// Stateful execution context shared across requests on an MCP server connection.
pub struct McpServerState {
    pub(crate) session: Session,
    control_port: Option<u16>,
    control_token: Option<String>,
    cached_default_token: Option<Option<String>>,
    control_conn: Option<live_control::PooledControlConnection>,
    control_handler: Option<LiveControlHandler>,
    last_live_sheet_inventory_hash: Option<u64>,
    workdir_guard: Option<WorkdirGuard>,
    pub(super) gui_host: Option<Box<dyn GuiSessionHost>>,
    gui_toolset_enabled: bool,
    enabled_toolsets: BTreeSet<CommandGroup>,
    pending_notifications: Vec<Value>,
    log_level: Option<McpLogLevel>,
    active_progress_token: Option<Value>,
    notification_sink: Option<NotificationSink>,
    initialized: bool,
    require_initialize: bool,
    shutting_down: bool,
    cancellation: CancellationRegistry,
    active_cancel_token: Option<Arc<AtomicBool>>,
    session_mutation_generation: u64,
    tasks: crate::protocol::tasks::TaskRegistry,
}

impl Drop for McpServerState {
    fn drop(&mut self) {
        self.tasks.cancel_all();
    }
}

impl fmt::Debug for McpServerState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("McpServerState");
        s.field("session", &self.session);
        s.field("control_port", &self.control_port)
            .field("has_control_token", &self.control_token.is_some())
            .field("has_cached_default_token", &self.cached_default_token.is_some())
            .field("has_pooled_control_conn", &self.control_conn.is_some())
            .field("has_control_handler", &self.control_handler.is_some())
            .field("workdir_guard", &self.workdir_guard);
        s.field("has_gui_host", &self.gui_host.is_some())
            .field("gui_toolset_enabled", &self.gui_toolset_enabled)
            .field("enabled_toolsets", &self.enabled_toolsets)
            .field("pending_notifications_len", &self.pending_notifications.len())
            .field("log_level", &self.log_level)
            .field("has_active_progress_token", &self.active_progress_token.is_some())
            .field("has_notification_sink", &self.notification_sink.is_some())
            .field("initialized", &self.initialized)
            .field("require_initialize", &self.require_initialize)
            .field("shutting_down", &self.shutting_down)
            .field("cancellation", &self.cancellation)
            .field("session_mutation_generation", &self.session_mutation_generation)
            .field("active_task_count", &self.tasks.active_count())
            .finish()
    }
}

impl Default for McpServerState {
    fn default() -> Self {
        Self::new()
    }
}

impl McpServerState {
    /// Construct a fresh headless MCP server state backed by an empty [`Session`].
    #[must_use]
    pub fn new() -> Self {
        Self::from_session(Session::new())
    }

    /// Wrap an existing headless [`Session`].
    #[must_use]
    pub fn from_session(session: Session) -> Self {
        let workdir_guard = session.path_policy().workdir_guard().cloned();
        Self {
            session,
            control_port: None,
            control_token: None,
            cached_default_token: None,
            control_conn: None,
            control_handler: None,
            last_live_sheet_inventory_hash: None,
            workdir_guard,
            gui_host: None,
            gui_toolset_enabled: false,
            enabled_toolsets: BTreeSet::new(),
            pending_notifications: Vec::new(),
            log_level: None,
            active_progress_token: None,
            notification_sink: None,
            initialized: false,
            require_initialize: false,
            shutting_down: false,
            cancellation: CancellationRegistry::new(),
            active_cancel_token: None,
            session_mutation_generation: 0,
            tasks: crate::protocol::tasks::TaskRegistry::new(),
        }
    }

    /// Construct an MCP server state attached to a running desktop window listening on
    /// `127.0.0.1:<port>`.
    ///
    /// Live-attached server states cannot subsequently enable `--workdir` confinement because
    /// `--workdir` cannot confine file operations inside the external desktop host process.
    pub fn with_control_port(port: u16) -> Result<Self, String> {
        if port == 0 {
            return Err(String::from("control port must be in 1..=65535"));
        }
        let mut state = Self::new();
        state.control_port = Some(port);
        Ok(state)
    }

    /// Attach an in-process JSON-lines control dispatcher for sandboxed integration tests.
    #[doc(hidden)]
    pub fn with_control_handler<F>(mut self, handler: F) -> Self
    where
        F: FnMut(&str, Value) -> Result<Value, String> + Send + 'static,
    {
        self.control_handler = Some(Box::new(handler));
        self
    }

    /// Construct a headless MCP server state whose file operations are confined strictly inside `workdir`.
    ///
    /// Confined server states cannot subsequently attach a live `control_port` because `--workdir`
    /// cannot confine file operations inside an external desktop host process.
    pub fn with_workdir(workdir: &Path) -> Result<Self, PlatformError> {
        let guard = WorkdirGuard::new(workdir)?;
        let session = Session::new().with_path_policy(ExternalPathPolicy::from_guard(guard));
        Ok(Self::from_session(session))
    }

    /// Construct an MCP server state backed by an in-process [`GuiSessionHost`].
    #[must_use]
    pub fn with_gui_host(host: Box<dyn GuiSessionHost>) -> Self {
        let mut state = Self::from_session(Session::new());
        state.gui_host = Some(host);
        state.sync_policies_to_hosted_session();
        state
    }

    /// Attach or clear a canonical [`WorkdirGuard`] confinement root on this server state.
    ///
    /// Returns [`PlatformError::InvalidPath`] when a live desktop `control_port` is configured,
    /// because `--workdir` cannot confine file operations executed inside a live-attached desktop
    /// host process.
    pub fn set_workdir(&mut self, workdir: Option<&Path>) -> Result<(), PlatformError> {
        if workdir.is_some() && self.control_port.is_some() {
            return Err(PlatformError::InvalidPath {
                reason: String::from(
                    "cannot combine --workdir with --control-port: `--workdir` cannot confine file operations on a live-attached desktop host",
                ),
            });
        }
        let policy = match workdir {
            Some(dir) => {
                let guard = WorkdirGuard::new(dir)?;
                self.workdir_guard = Some(guard.clone());
                ExternalPathPolicy::from_guard(guard)
            }
            None => {
                self.workdir_guard = None;
                ExternalPathPolicy::Unconstrained
            }
        };
        self.session.set_path_policy(policy.clone());
        if let Some(host) = self.gui_host.as_mut()
            && let Some(hosted) = host.hosted_session_mut()
        {
            hosted.set_path_policy(policy);
        }
        Ok(())
    }

    pub(crate) fn effective_path_policy(&self) -> ExternalPathPolicy {
        if let Some(guard) = self.workdir_guard.as_ref() {
            return ExternalPathPolicy::from_guard(guard.clone());
        }
        if *self.session().path_policy() == ExternalPathPolicy::RejectExternal || *self.session.path_policy() == ExternalPathPolicy::RejectExternal {
            return ExternalPathPolicy::RejectExternal;
        }
        if let ExternalPathPolicy::Workdir(guard) = self.session().path_policy() {
            return ExternalPathPolicy::from_guard(guard.clone());
        }
        ExternalPathPolicy::Unconstrained
    }

    fn sync_policies_to_hosted_session(&mut self) {
        let path_policy = self.effective_path_policy();
        if let Some(host) = self.gui_host.as_mut()
            && let Some(hosted) = host.hosted_session_mut()
            && *hosted.path_policy() != path_policy
            && path_policy != ExternalPathPolicy::Unconstrained
        {
            hosted.set_path_policy(path_policy);
        }
    }

    fn bump_session_mutation_generation(&mut self) {
        self.session_mutation_generation = self.session_mutation_generation.wrapping_add(1);
        self.task_registry().prune_stale_sessions(self.session_mutation_generation);
    }

    /// Execute `f` against the active [`Session`] (the attached `GuiSessionHost` session when
    /// available, otherwise `self.session`), and notify the GUI host after mutation.
    pub(crate) fn mutate_active_session<R>(&mut self, f: impl FnOnce(&mut Session) -> R) -> R {
        self.bump_session_mutation_generation();
        if let Some(host) = self.gui_host.as_mut()
            && host.hosted_session().is_some()
            && let Some(hosted) = host.hosted_session_mut()
        {
            let res = f(hosted);
            host.sync_after_session_mutation();
            return res;
        }
        f(&mut self.session)
    }

    /// Execute a fallible command closure against the active [`Session`], bumping
    /// `session_mutation_generation` and syncing the GUI host after a successful document mutation
    /// or a change to the session's persisted-file state.
    pub(crate) fn try_mutate_active_session<T, E>(&mut self, mutates_document: bool, f: impl FnOnce(&mut Session) -> Result<T, E>) -> Result<T, E> {
        let run = |session: &mut Session| {
            let path = session.file_path().map(std::path::Path::to_path_buf);
            let fingerprint = session.file_fingerprint().cloned();
            let dirty = session.is_dirty();
            let res = f(session);
            let changed = (res.is_ok() && mutates_document)
                || session.file_path() != path.as_deref()
                || session.file_fingerprint() != fingerprint.as_ref()
                || session.is_dirty() != dirty;
            (res, changed)
        };
        let (res, changed) = if let Some(host) = self.gui_host.as_mut()
            && host.hosted_session().is_some()
            && let Some(hosted) = host.hosted_session_mut()
        {
            let (out, changed) = run(hosted);
            if changed {
                host.sync_after_session_mutation();
            }
            (out, changed)
        } else {
            run(&mut self.session)
        };
        if changed {
            self.bump_session_mutation_generation();
        }
        res
    }

    /// Replace the active [`Session`] (or hosted `GuiSessionHost` session) while preserving
    /// configured `--workdir` policies across `open_file` reloads and rollbacks.
    pub(crate) fn install_session(&mut self, mut session: Session) {
        self.bump_session_mutation_generation();
        let current_policy = self.effective_path_policy();
        if current_policy != ExternalPathPolicy::Unconstrained {
            session.set_path_policy(current_policy);
        }
        if let Some(host) = self.gui_host.as_mut()
            && let Some(hosted) = host.hosted_session_mut()
        {
            *hosted = session;
            host.sync_after_session_mutation();
            return;
        }
        self.session = session;
    }

    /// Monotonic generation counter bumped whenever the backing [`Session`] is mutated or replaced.
    #[must_use]
    pub(crate) const fn session_mutation_generation(&self) -> u64 {
        self.session_mutation_generation
    }

    /// Snapshot this headless state into a `Send` transfer payload for background async task execution.
    #[must_use]
    pub(crate) fn snapshot_for_async_task(&self) -> HeadlessTaskSnapshot {
        HeadlessTaskSnapshot {
            session: self.session.clone(),
            workdir_guard: self.workdir_guard.clone(),
            gui_toolset_enabled: self.gui_toolset_enabled,
            enabled_toolsets: self.enabled_toolsets.clone(),
            log_level: self.log_level,
            initialized: self.initialized,
        }
    }

    /// Consume this standalone state and return its owned [`Session`].
    #[must_use]
    pub(crate) fn into_session(mut self) -> Session {
        std::mem::take(&mut self.session)
    }

    /// Active [`WorkdirGuard`] confinement root, when configured.
    #[must_use]
    pub fn workdir_guard(&self) -> Option<&WorkdirGuard> {
        self.workdir_guard.as_ref()
    }

    /// Borrow the active backing [`Session`] (the attached `GuiSessionHost` session when hosted,
    /// otherwise this state's standalone session).
    #[must_use]
    pub fn session(&self) -> &Session {
        if let Some(hosted) = self.gui_host.as_deref().and_then(GuiSessionHost::hosted_session) {
            return hosted;
        }
        &self.session
    }

    /// Mutably borrow the active backing [`Session`].
    pub fn session_mut(&mut self) -> &mut Session {
        self.bump_session_mutation_generation();
        let has_hosted = self.gui_host.as_deref().and_then(GuiSessionHost::hosted_session).is_some();
        if has_hosted
            && let Some(host) = self.gui_host.as_mut()
            && let Some(hosted) = host.hosted_session_mut()
        {
            return hosted;
        }
        &mut self.session
    }

    /// Configured live desktop control port on `127.0.0.1`, if attached.
    #[must_use]
    pub fn control_port(&self) -> Option<u16> {
        self.control_port
    }

    /// Attach or detach a live desktop control port on `127.0.0.1`.
    ///
    /// Rejects port `0` and rejects attaching a live `control_port` when `--workdir` confinement
    /// is configured, because `--workdir` cannot confine file operations executed inside a
    /// live-attached desktop host process.
    pub fn set_control_port(&mut self, port: Option<u16>) -> Result<(), String> {
        if port == Some(0) {
            return Err(String::from("control port must be in 1..=65535"));
        }
        if port.is_some() && (self.workdir_guard.is_some() || self.session().path_policy().workdir_guard().is_some()) {
            return Err(String::from(
                "cannot combine --control-port with --workdir: `--workdir` cannot confine file operations on a live-attached desktop host",
            ));
        }
        if self.control_port != port {
            self.control_conn = None;
            self.cached_default_token = None;
            self.last_live_sheet_inventory_hash = None;
        }
        self.control_port = port;
        Ok(())
    }

    /// Explicit authentication token configured for live `--control` connections, if set.
    #[must_use]
    pub fn control_token(&self) -> Option<&str> {
        self.control_token.as_deref()
    }

    /// Fluent builder to attach an explicit `ControlAuth` token for live `--control` requests.
    pub fn with_control_token(mut self, token: impl AsRef<str>) -> Result<Self, String> {
        self.set_control_token(Some(token.as_ref()))?;
        Ok(self)
    }

    /// Attach or clear an explicit `ControlAuth` token for live `--control` requests.
    pub fn set_control_token(&mut self, token: Option<&str>) -> Result<(), String> {
        self.control_token = token.map(live_control::validate_control_token).transpose()?;
        self.control_conn = None;
        self.cached_default_token = None;
        Ok(())
    }

    fn resolved_control_token_with(
        &mut self,
        port: u16,
        resolve_default: &mut impl FnMut(u16) -> Result<Option<String>, StructuredErrorPayload>,
    ) -> Result<Option<String>, StructuredErrorPayload> {
        if let Some(ref explicit) = self.control_token {
            return Ok(Some(explicit.clone()));
        }
        if let Some(ref cached) = self.cached_default_token {
            return Ok(cached.clone());
        }
        let resolved = resolve_default(port)?;
        self.cached_default_token = Some(resolved.clone());
        Ok(resolved)
    }

    pub(crate) fn send_live_control(&mut self, method: &str, params: Value) -> Result<Value, StructuredErrorPayload> {
        self.send_live_control_with_resolver(method, params, live_control::resolve_default_control_token)
    }

    pub(crate) fn send_live_control_with_resolver(
        &mut self,
        method: &str,
        params: Value,
        mut resolve_default: impl FnMut(u16) -> Result<Option<String>, StructuredErrorPayload>,
    ) -> Result<Value, StructuredErrorPayload> {
        let Some(port) = self.control_port() else {
            return Err(StructuredErrorPayload::new(ErrorCode::Conflict, "live control request attempted without an attached --control-port"));
        };
        if let Some(ref mut handler) = self.control_handler {
            return (handler)(method, params).map_err(|msg| {
                let lower = msg.to_ascii_lowercase();
                let code = if lower.contains("not found") {
                    ErrorCode::NotFound
                } else if lower.contains("cancelled") {
                    ErrorCode::Cancelled
                } else if lower.contains("exceeds maximum control line size") || (lower.contains("control response") && lower.contains("exceeds")) {
                    ErrorCode::ResourceLimit
                } else {
                    ErrorCode::BadInput
                };
                StructuredErrorPayload::new(code, msg)
            });
        }
        let token = self.resolved_control_token_with(port, &mut resolve_default)?;
        match live_control::send_control_pooled(&mut self.control_conn, port, token.as_deref(), method, &params) {
            Ok(val) => Ok(val),
            Err(err) if self.control_token.is_none() && live_control::is_unauthorized_error(&err) => {
                // Re-read the default disk/env token once in case the desktop rotated its token file.
                self.cached_default_token = None;
                self.control_conn = None;
                let refreshed = self.resolved_control_token_with(port, &mut resolve_default)?;
                if refreshed == token {
                    return Err(err);
                }
                live_control::send_control_pooled(&mut self.control_conn, port, refreshed.as_deref(), method, &params)
            }
            Err(err) => Err(err),
        }
    }

    #[cfg(test)]
    pub(crate) fn has_pooled_control_connection(&self) -> bool {
        self.control_conn.is_some()
    }

    #[cfg(test)]
    pub(crate) fn backdate_pooled_control_connection(&mut self, ago: std::time::Duration) {
        if let Some(conn) = self.control_conn.as_mut() {
            conn.backdate_last_used(ago);
        }
    }

    #[cfg(test)]
    pub(crate) fn seed_cached_default_token_for_test(&mut self, token: Option<String>) {
        self.cached_default_token = Some(token);
    }

    /// Borrow the set of currently enabled per-command toolset groups.
    #[must_use]
    pub fn enabled_toolsets(&self) -> &BTreeSet<CommandGroup> {
        &self.enabled_toolsets
    }

    /// Return `true` when `group` has been enabled on this connection.
    #[must_use]
    pub fn is_toolset_enabled(&self, group: CommandGroup) -> bool {
        self.enabled_toolsets.contains(&group)
    }

    /// Enable or disable `group`, returning `true` when the active set changed.
    pub fn set_toolset_enabled(&mut self, group: CommandGroup, enabled: bool) -> bool {
        if enabled { self.enabled_toolsets.insert(group) } else { self.enabled_toolsets.remove(&group) }
    }

    /// Queue an outgoing JSON-RPC `notifications/tools/list_changed` notification for emission.
    pub fn queue_tools_list_changed(&mut self) {
        self.pending_notifications.push(json!({
            "jsonrpc": "2.0",
            "method": "notifications/tools/list_changed"
        }));
    }

    /// Queue an outgoing JSON-RPC `notifications/resources/list_changed` notification for emission.
    pub fn queue_resources_list_changed(&mut self) {
        self.pending_notifications.push(json!({
            "jsonrpc": "2.0",
            "method": "notifications/resources/list_changed"
        }));
    }

    /// Configure the minimum RFC 5424 severity level for outgoing `notifications/message` logs.
    pub const fn set_log_level(&mut self, level: Option<McpLogLevel>) {
        self.log_level = level;
    }

    /// Return the currently configured minimum MCP logging level, if any.
    #[must_use]
    pub const fn log_level(&self) -> Option<McpLogLevel> {
        self.log_level
    }

    /// Set the active `_meta.progressToken` for the in-flight request, returning the previous token.
    pub fn set_active_progress_token(&mut self, token: Option<Value>) -> Option<Value> {
        std::mem::replace(&mut self.active_progress_token, token)
    }

    /// Borrow the active `_meta.progressToken` for the in-flight request, if any.
    #[must_use]
    pub fn active_progress_token(&self) -> Option<&Value> {
        self.active_progress_token.as_ref()
    }

    /// Install a live notification sink invoked immediately by [`Self::emit_notification`].
    pub fn set_notification_sink(&mut self, sink: Box<dyn FnMut(Value) + Send>) {
        self.notification_sink = Some(sink);
    }

    /// Remove and return the currently installed live notification sink, if any.
    pub fn take_notification_sink(&mut self) -> Option<Box<dyn FnMut(Value) + Send>> {
        self.notification_sink.take()
    }

    /// Return `true` when a live notification sink is currently installed.
    #[must_use]
    pub fn has_notification_sink(&self) -> bool {
        self.notification_sink.is_some()
    }

    /// Emit an outgoing JSON-RPC notification immediately through the active sink when installed,
    /// or buffer it in `pending_notifications` otherwise.
    pub fn emit_notification(&mut self, notif: Value) {
        if let Some(sink) = self.notification_sink.as_mut() {
            sink(notif);
        } else {
            self.pending_notifications.push(notif);
        }
    }

    /// Emit a `notifications/progress` frame when an active `_meta.progressToken` is set.
    pub fn emit_progress(&mut self, progress: u64, total: Option<u64>, message: Option<&str>) {
        let Some(token) = self.active_progress_token.clone() else {
            return;
        };
        self.emit_notification(build_progress_notification(&token, progress, total, message));
    }

    /// Emit a `notifications/message` log frame when the client has configured a `log_level`
    /// threshold at or below `level`.
    pub fn emit_log(&mut self, level: McpLogLevel, logger: &str, data: Value) {
        let Some(min_level) = self.log_level else {
            return;
        };
        if level < min_level {
            return;
        }
        self.emit_notification(json!({
            "jsonrpc": "2.0",
            "method": "notifications/message",
            "params": {
                "level": level.as_str(),
                "logger": logger,
                "data": data,
            }
        }));
    }

    /// Zero-allocation deterministic 64-bit hash over `(section, id, title)` of all sheets in the
    /// active headless session, used to detect sheet additions, deletions, or renames for
    /// `notifications/resources/list_changed`.
    #[must_use]
    pub(crate) fn sheet_inventory_hash(&self) -> u64 {
        let doc = self.session().document();
        let mut hash = FNV1A_OFFSET_BASIS;
        for s in &doc.data_sheets {
            hash_inventory_entry(&mut hash, 1, s.id.as_str(), &s.title);
        }
        for s in &doc.info_sheets {
            hash_inventory_entry(&mut hash, 2, s.id.as_str(), &s.title);
        }
        for s in &doc.result_sheets {
            hash_inventory_entry(&mut hash, 3, s.id.as_str(), s.title());
        }
        for s in &doc.graph_sheets {
            hash_inventory_entry(&mut hash, 4, s.id.as_str(), &s.title);
        }
        for s in &doc.layout_sheets {
            hash_inventory_entry(&mut hash, 5, s.id.as_str(), &s.title);
        }
        hash
    }

    /// Seed the cached live-attach sheet inventory hash from a full `doc.inspect` snapshot without
    /// emitting a notification.
    pub(crate) fn seed_live_inventory_hash(&mut self, snap: &Value) {
        if let Some(hash) = hash_live_inspect_inventory(snap) {
            self.last_live_sheet_inventory_hash = Some(hash);
        }
    }

    /// Update the cached live-attach sheet inventory hash from a full `doc.inspect` snapshot.
    ///
    /// Returns `Some(true)` if a prior hash existed and changed, `Some(false)` if unchanged, or
    /// `None` if no prior hash was recorded yet (seeding the hash for future comparisons) or `snap`
    /// lacked inventory arrays.
    pub(crate) fn update_live_inventory_hash(&mut self, snap: &Value) -> Option<bool> {
        let next = hash_live_inspect_inventory(snap)?;
        let prev = self.last_live_sheet_inventory_hash.replace(next);
        prev.map(|old| old != next)
    }

    /// Deterministic snapshot of sheet `(id, title)` pairs in the active headless session, used
    /// to detect sheet additions, deletions, or renames for `notifications/resources/list_changed`.
    #[must_use]
    pub fn sheet_inventory_fingerprint(&self) -> Vec<(String, String)> {
        let doc = self.session().document();
        let mut out = Vec::with_capacity(doc.total_sheet_count());
        for s in &doc.data_sheets {
            out.push((s.id.as_str().to_owned(), s.title.clone()));
        }
        for s in &doc.info_sheets {
            out.push((s.id.as_str().to_owned(), s.title.clone()));
        }
        for s in &doc.result_sheets {
            out.push((s.id.as_str().to_owned(), s.title().to_owned()));
        }
        for s in &doc.graph_sheets {
            out.push((s.id.as_str().to_owned(), s.title.clone()));
        }
        for s in &doc.layout_sheets {
            out.push((s.id.as_str().to_owned(), s.title.clone()));
        }
        out
    }

    /// Drain all queued server-to-client JSON-RPC notifications in FIFO order.
    pub fn take_pending_notifications(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.pending_notifications)
    }

    /// Inspect queued outbound notifications without draining them.
    #[must_use]
    pub fn pending_notifications(&self) -> &[Value] {
        &self.pending_notifications
    }

    /// Record whether MCP `initialize` / `notifications/initialized` has been observed.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Mark this server session as initialized.
    pub fn mark_initialized(&mut self) {
        self.initialized = true;
    }

    /// Fluent builder to enforce that `initialize` must precede operational requests on this session.
    #[must_use]
    pub const fn with_require_initialize(mut self, require: bool) -> Self {
        self.require_initialize = require;
        self
    }

    /// Configure whether operational requests require an explicit prior `initialize` handshake.
    pub const fn set_require_initialize(&mut self, require: bool) {
        self.require_initialize = require;
    }

    /// Return `true` when operational requests require a prior `initialize` handshake.
    #[must_use]
    pub const fn requires_initialize(&self) -> bool {
        self.require_initialize
    }

    /// Return `true` after a `shutdown` request has been processed on this connection.
    #[must_use]
    pub const fn is_shutting_down(&self) -> bool {
        self.shutting_down
    }

    /// Mark this server state as shutting down so subsequent operational requests are rejected.
    pub fn mark_shutting_down(&mut self) {
        self.shutting_down = true;
        self.tasks.cancel_all();
    }

    /// Return a cloneable handle to this server's bounded async [`TaskRegistry`].
    #[must_use]
    pub(crate) fn task_registry(&self) -> crate::protocol::tasks::TaskRegistry {
        self.tasks.clone()
    }

    /// Return a cloneable handle to this server's thread-safe [`CancellationRegistry`].
    #[must_use]
    pub fn cancellation_registry(&self) -> CancellationRegistry {
        self.cancellation.clone()
    }

    /// Signal cooperative cancellation for a JSON-RPC `request_id` (as triggered by `notifications/cancelled`).
    pub fn cancel_request(&mut self, request_id: &Value) -> bool {
        self.cancellation.cancel(request_id)
    }

    pub(crate) fn current_cancel_token(&self) -> Arc<AtomicBool> {
        self.active_cancel_token.clone().unwrap_or_else(|| Arc::new(AtomicBool::new(false)))
    }

    pub(crate) fn set_active_cancel_token(&mut self, token: Option<Arc<AtomicBool>>) -> Option<Arc<AtomicBool>> {
        std::mem::replace(&mut self.active_cancel_token, token)
    }

    /// Attach or clear an in-process [`GuiSessionHost`].
    pub fn set_gui_host(&mut self, host: Option<Box<dyn GuiSessionHost>>) {
        self.gui_host = host;
        self.sync_policies_to_hosted_session();
    }

    /// Return `true` when an in-process [`GuiSessionHost`] is attached.
    #[must_use]
    pub fn has_gui_host(&self) -> bool {
        self.gui_host.is_some()
    }

    /// Borrow the attached [`GuiSessionHost`], if present.
    #[must_use]
    pub fn gui_host(&self) -> Option<&dyn GuiSessionHost> {
        self.gui_host.as_deref()
    }

    /// Mutably borrow the attached [`GuiSessionHost`], if present.
    pub fn gui_host_mut(&mut self) -> Option<&mut (dyn GuiSessionHost + 'static)> {
        self.gui_host.as_deref_mut()
    }

    /// Return `true` when the progressive `gui` toolset has been explicitly enabled.
    #[must_use]
    pub const fn is_gui_toolset_enabled(&self) -> bool {
        self.gui_toolset_enabled
    }

    /// Enable or disable the progressive `gui` toolset in normal mode, returning `true` if changed.
    pub const fn set_gui_toolset_enabled(&mut self, enabled: bool) -> bool {
        let changed = self.gui_toolset_enabled != enabled;
        self.gui_toolset_enabled = enabled;
        changed
    }
}

/// `Send`-safe headless state snapshot transferred to an async MCP task worker thread.
pub(crate) struct HeadlessTaskSnapshot {
    session: Session,
    workdir_guard: Option<WorkdirGuard>,
    gui_toolset_enabled: bool,
    enabled_toolsets: BTreeSet<CommandGroup>,
    log_level: Option<McpLogLevel>,
    initialized: bool,
}

impl HeadlessTaskSnapshot {
    #[must_use]
    pub(crate) fn into_state(self) -> McpServerState {
        let mut state = McpServerState::from_session(self.session);
        state.workdir_guard = self.workdir_guard;
        state.gui_toolset_enabled = self.gui_toolset_enabled;
        state.enabled_toolsets = self.enabled_toolsets;
        state.log_level = self.log_level;
        state.initialized = self.initialized;
        state
    }
}

/// JSON Schema and behavioral annotation descriptor exposed in MCP `tools/list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
    #[serde(rename = "outputSchema", default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    pub annotations: ToolAnnotations,
}

/// Content item returned inside an MCP `tools/call` response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    Image {
        data: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

/// Result envelope returned by MCP `tools/call`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallResult {
    pub content: Vec<ContentBlock>,
    #[serde(rename = "isError")]
    pub is_error: bool,
    #[serde(rename = "structuredContent", default, skip_serializing_if = "Option::is_none")]
    pub structured_content: Option<Value>,
}

impl ToolCallResult {
    /// Construct a non-error text result.
    #[must_use]
    pub fn ok_text(text: impl Into<String>) -> Self {
        Self { content: vec![ContentBlock::Text { text: text.into() }], is_error: false, structured_content: None }
    }

    /// Construct a compact JSON text result with matching `structuredContent` from an owned
    /// [`Value`] without cloning through `serde_json::to_value`.
    pub fn ok_json_value(structured: Value) -> Result<Self, ToolCallError> {
        let text = serde_json::to_string(&structured).map_err(|err| ToolCallError::Execution(format!("JSON serialization error: {err}")))?;
        Ok(Self { content: vec![ContentBlock::Text { text }], is_error: false, structured_content: Some(structured) })
    }

    /// Construct a compact JSON text result with matching `structuredContent`.
    pub fn ok_json(value: &impl Serialize) -> Result<Self, ToolCallError> {
        let structured = serde_json::to_value(value).map_err(|err| ToolCallError::Execution(format!("JSON serialization error: {err}")))?;
        Self::ok_json_value(structured)
    }

    /// Construct a compact JSON [`ToolCallResult`] while enforcing both `max_raw_bytes` on the
    /// serialized `structuredContent` JSON and `max_wire_bytes` on the complete wire-escaped
    /// [`ToolCallResult`] envelope (preventing quote/backslash escaping inside `content[0].text`
    /// from overflowing transport response limits).
    ///
    /// Returns `Ok(None)` without allocating past the raw byte bound when either limit is exceeded.
    pub fn ok_json_bounded(structured: Value, max_raw_bytes: usize, max_wire_bytes: usize) -> Result<Option<Self>, ToolCallError> {
        // Exact wire framing of `ToolCallResult` with one `ContentBlock::Text`, `isError: false`,
        // and `structuredContent`:
        // `{"content":[{"type":"text","text":` (34) + quoted_text +
        // `}],"isError":false,"structuredContent":` (39) + raw_text + `}` (1)
        const ENVELOPE_OVERHEAD: usize = 74;
        let wire_implied_raw_cap = max_wire_bytes.saturating_sub(ENVELOPE_OVERHEAD.saturating_add(2)) / 2;
        let effective_raw_cap = max_raw_bytes.min(wire_implied_raw_cap);
        let mut writer = BoundedVecWriter::new(effective_raw_cap);
        if let Err(err) = serde_json::to_writer(&mut writer, &structured) {
            if writer.exceeded() {
                return Ok(None);
            }
            return Err(ToolCallError::Execution(format!("JSON serialization error: {err}")));
        }
        let text =
            String::from_utf8(writer.into_inner()).map_err(|err| ToolCallError::Execution(format!("JSON UTF-8 serialization error: {err}")))?;
        let Some(remaining_for_quoted_text) = max_wire_bytes.checked_sub(ENVELOPE_OVERHEAD.saturating_add(text.len())) else {
            return Ok(None);
        };
        if serialized_json_len_bounded(&text, remaining_for_quoted_text).is_none() {
            return Ok(None);
        }
        Ok(Some(Self { content: vec![ContentBlock::Text { text }], is_error: false, structured_content: Some(structured) }))
    }

    /// Convert this result into a JSON [`Value`] by moving its owned buffers without cloning.
    #[must_use]
    pub fn into_value(self) -> Value {
        let content: Vec<Value> = self
            .content
            .into_iter()
            .map(|block| match block {
                ContentBlock::Text { text } => {
                    let mut m = Map::with_capacity(2);
                    m.insert(String::from("type"), Value::String(String::from("text")));
                    m.insert(String::from("text"), Value::String(text));
                    Value::Object(m)
                }
                ContentBlock::Image { data, mime_type } => {
                    let mut m = Map::with_capacity(3);
                    m.insert(String::from("type"), Value::String(String::from("image")));
                    m.insert(String::from("data"), Value::String(data));
                    m.insert(String::from("mimeType"), Value::String(mime_type));
                    Value::Object(m)
                }
            })
            .collect();
        let mut obj = Map::with_capacity(3);
        obj.insert(String::from("content"), Value::Array(content));
        obj.insert(String::from("isError"), Value::Bool(self.is_error));
        if let Some(sc) = self.structured_content {
            obj.insert(String::from("structuredContent"), sc);
        }
        Value::Object(obj)
    }

    /// Construct a structured domain/execution error result (`isError: true`).
    #[must_use]
    pub fn error_text(message: impl Into<String>) -> Self {
        errors::result_from_error_message(message.into())
    }

    /// Construct a canonical structured error result from an [`EngineError`].
    #[must_use]
    pub fn from_engine_error(err: &EngineError) -> Self {
        errors::result_from_engine_error(err)
    }

    /// Construct a canonical structured error result from a [`StructuredErrorPayload`].
    #[must_use]
    pub fn structured_error(payload: &StructuredErrorPayload) -> Self {
        errors::result_from_payload(payload)
    }
}

/// Protocol-level or execution-level failure returned by [`call_tool`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolCallError {
    /// Tool name is not currently enabled or registered.
    UnknownTool(String),
    /// Caller supplied malformed or out-of-range tool arguments (`-32602`).
    InvalidParams(String),
    /// Domain, file I/O, or engine execution error (surfaced as MCP `isError: true`).
    Execution(String),
}

impl fmt::Display for ToolCallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTool(name) => write!(f, "unknown tool: {name}"),
            Self::InvalidParams(msg) | Self::Execution(msg) => f.write_str(msg),
        }
    }
}

pub(crate) fn build_progress_notification(token: &Value, progress: u64, total: Option<u64>, message: Option<&str>) -> Value {
    let mut params = Map::new();
    params.insert(String::from("progressToken"), token.clone());
    params.insert(String::from("progress"), json!(progress));
    if let Some(total_val) = total {
        params.insert(String::from("total"), json!(total_val));
    }
    if let Some(msg) = message
        && !msg.is_empty()
    {
        params.insert(String::from("message"), Value::String(msg.to_owned()));
    }
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/progress",
        "params": Value::Object(params),
    })
}

const FNV1A_OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;

fn fnv1a_update(hash: &mut u64, bytes: &[u8]) {
    const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

fn hash_inventory_entry(hash: &mut u64, section_tag: u8, id: &str, title: &str) {
    fnv1a_update(hash, &[section_tag]);
    fnv1a_update(hash, &(id.len() as u64).to_le_bytes());
    fnv1a_update(hash, id.as_bytes());
    fnv1a_update(hash, &(title.len() as u64).to_le_bytes());
    fnv1a_update(hash, title.as_bytes());
}

fn hash_live_inspect_inventory(snap: &Value) -> Option<u64> {
    let obj = snap.as_object()?;
    let sections: [(&str, u8); 5] = [("data_sheets", 1), ("info_sheets", 2), ("result_sheets", 3), ("graph_sheets", 4), ("layout_sheets", 5)];
    if sections.iter().any(|(key, _)| obj.get(*key).is_some_and(Value::is_array)) {
        let mut hash = FNV1A_OFFSET_BASIS;
        for (key, tag) in sections {
            if let Some(arr) = obj.get(key).and_then(Value::as_array) {
                for item in arr {
                    let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                    if !id.is_empty() {
                        let title = item.get("title").and_then(Value::as_str).unwrap_or(id);
                        hash_inventory_entry(&mut hash, tag, id, title);
                    }
                }
            }
        }
        return Some(hash);
    }
    // Lightweight flat `sheets` inventory fallback: `[{ section, id, title }]`.
    let sheets = obj.get("sheets").and_then(Value::as_array)?;
    let mut hash = FNV1A_OFFSET_BASIS;
    for item in sheets {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
        if !id.is_empty() {
            let tag = match item.get("section").and_then(Value::as_str) {
                Some("data" | "Data" | "data_sheets") => 1,
                Some("info" | "Info" | "info_sheets") => 2,
                Some("result" | "results" | "Result" | "result_sheets") => 3,
                Some("graph" | "graphs" | "Graph" | "graph_sheets") => 4,
                Some("layout" | "layouts" | "Layout" | "layout_sheets") => 5,
                _ => 0,
            };
            let title = item.get("title").and_then(Value::as_str).unwrap_or(id);
            hash_inventory_entry(&mut hash, tag, id, title);
        }
    }
    Some(hash)
}

pub(crate) fn deserialize_args<T: DeserializeOwned>(tool_name: &str, args: &Map<String, Value>) -> Result<T, ToolCallError> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|err| ToolCallError::InvalidParams(format!("invalid {tool_name} arguments: {err}")))
}

pub(crate) fn trim_opt_non_empty(value: Option<String>, key: &str) -> Result<Option<String>, ToolCallError> {
    let Some(s) = value else {
        return Ok(None);
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(ToolCallError::InvalidParams(format!("parameter \"{key}\" must not be blank")));
    }
    Ok(Some(trimmed.to_owned()))
}

pub(crate) fn trim_required_non_empty(value: String, key: &str) -> Result<String, ToolCallError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ToolCallError::InvalidParams(format!("missing or empty string parameter \"{key}\"")));
    }
    Ok(trimmed.to_owned())
}

pub(crate) fn validate_command_params_value(value: Option<Value>) -> Result<Value, ToolCallError> {
    match value {
        None | Some(Value::Null) => Ok(Value::Object(Map::new())),
        Some(v) if v.is_object() => Ok(v),
        Some(_) => Err(ToolCallError::InvalidParams(String::from("\"params\" must be a JSON object"))),
    }
}

pub(crate) fn required_non_empty_str(args: &Map<String, Value>, key: &str) -> Result<String, ToolCallError> {
    optional_non_empty_str(args, key)?.ok_or_else(|| ToolCallError::InvalidParams(format!("missing or empty string parameter \"{key}\"")))
}

pub(crate) fn optional_non_empty_str(args: &Map<String, Value>, key: &str) -> Result<Option<String>, ToolCallError> {
    let Some(val) = args.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(s) = val.as_str() else {
        return Err(ToolCallError::InvalidParams(format!("parameter \"{key}\" must be a string")));
    };
    trim_opt_non_empty(Some(s.to_owned()), key)
}

pub(crate) fn optional_bool(args: &Map<String, Value>, key: &str) -> Result<Option<bool>, ToolCallError> {
    let Some(val) = args.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    val.as_bool().map(Some).ok_or_else(|| ToolCallError::InvalidParams(format!("parameter \"{key}\" must be a boolean")))
}

pub(crate) fn optional_u32_bounded(args: &Map<String, Value>, key: &str, min: u32, max: u32) -> Result<Option<u32>, ToolCallError> {
    let Some(val) = args.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(num) = val.as_u64() else {
        return Err(ToolCallError::InvalidParams(format!("parameter \"{key}\" must be a positive integer")));
    };
    let parsed = u32::try_from(num).map_err(|_| ToolCallError::InvalidParams(format!("parameter \"{key}\" out of range [{min}, {max}]")))?;
    if parsed < min || parsed > max {
        return Err(ToolCallError::InvalidParams(format!("parameter \"{key}\" must be in [{min}, {max}]")));
    }
    Ok(Some(parsed))
}
