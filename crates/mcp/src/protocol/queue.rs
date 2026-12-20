//! Bounded concurrent stdio frame queue and cooperative cancellation interception.

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};
use std::sync::{Arc, mpsc};

use curvebook_math::SafeClamp;
use curvebook_platform::sync::Mutex;
use serde_json::Value;

use super::framing::{NextFrame, extract_jsonrpc_id_prefix, read_next_frame, write_response};
use super::{
    ERR_SERVER_BUSY, FramingMode, ID_SNIFF_BYTES, JsonRpcResponse, MAX_QUEUED_BYTES, MAX_QUEUED_FRAMES, MAX_REQUEST_BYTES,
    dispatch_and_write_payload, extract_cancelled_request_id,
};
use crate::tools::McpServerState;

enum QueuedFrame {
    Payload { bytes: Vec<u8>, mode: FramingMode },
    RecoverableError { id: Value, mode: FramingMode, code: i64, message: String },
}

enum TerminalEvent {
    Eof,
    FatalError { id: Value, mode: FramingMode, code: i64, message: String },
    IoError(io::Error),
}

enum PoppedItem {
    OverloadError { id: Value, mode: FramingMode },
    Frame(QueuedFrame),
    Terminal(TerminalEvent),
}

#[derive(Default)]
struct QueueState {
    frames: VecDeque<QueuedFrame>,
    queued_bytes: usize,
    overload_errors: VecDeque<(Value, FramingMode)>,
    terminal: Option<TerminalEvent>,
    peak_frames: usize,
    peak_bytes: usize,
    closed: bool,
    reader_done: bool,
}

impl QueueState {
    /// Queue a `server busy` reply for a frame dropped because the queue is full, returning `true`
    /// when a new reply was queued.
    ///
    /// Every dropped frame is answered (`CB-1126`): a frame whose id cannot be sniffed (a batch
    /// array, or an `"id"` after the sniff prefix) gets a null-id busy error, and once
    /// [`MAX_QUEUED_FRAMES`] per-id errors are pending, further drops coalesce into one trailing
    /// null-id busy error instead of vanishing. Consecutive null-id errors are indistinguishable
    /// to the client, so they coalesce too, which keeps the error queue bounded at
    /// `MAX_QUEUED_FRAMES + 1` entries.
    fn push_overload_error(&mut self, id: Value, mode: FramingMode) -> bool {
        if !id.is_null() && self.overload_errors.len() < MAX_QUEUED_FRAMES {
            self.overload_errors.push_back((id, mode));
            return true;
        }
        if self.overload_errors.back().is_some_and(|(pending, _)| pending.is_null()) {
            return false;
        }
        self.overload_errors.push_back((Value::Null, mode));
        true
    }
}

pub(super) struct BoundedFrameQueue {
    inner: Mutex<QueueState>,
    wake_tx: mpsc::SyncSender<()>,
    max_frames: usize,
    max_bytes: usize,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QueueSnapshot {
    pub(super) queued_frames: usize,
    pub(super) queued_bytes: usize,
    pub(super) overload_errors: usize,
    pub(super) peak_frames: usize,
    pub(super) peak_bytes: usize,
    pub(super) closed: bool,
}

impl BoundedFrameQueue {
    fn new(max_frames: usize, max_bytes: usize) -> (Self, mpsc::Receiver<()>) {
        let (wake_tx, wake_rx) = mpsc::sync_channel::<()>(1);
        (Self { inner: Mutex::named("mcp.stdio_frame_queue", QueueState::default()), wake_tx, max_frames, max_bytes }, wake_rx)
    }

    fn notify_consumer(&self) {
        let _ = self.wake_tx.try_send(());
    }

    fn is_closed(&self) -> bool {
        self.inner.lock().map_or(true, |state| state.closed)
    }

    fn try_push_payload(&self, bytes: Vec<u8>, mode: FramingMode) -> bool {
        let frame_len = bytes.len();
        {
            let Ok(mut state) = self.inner.lock() else {
                return false;
            };
            if state.closed {
                return false;
            }
            if state.frames.len() < self.max_frames && state.queued_bytes.saturating_add(frame_len) <= self.max_bytes {
                state.queued_bytes = state.queued_bytes.saturating_add(frame_len);
                state.frames.push_back(QueuedFrame::Payload { bytes, mode });
                state.peak_frames = state.peak_frames.max(state.frames.len());
                state.peak_bytes = state.peak_bytes.max(state.queued_bytes);
                drop(state);
                self.notify_consumer();
                return true;
            }
        }

        // Queue is full: sniff best-effort JSON-RPC id, drop payload immediately to release
        // memory, and continue reading stdin so cancellation frames are never stalled.
        let id = sniff_payload_id(&bytes);
        drop(bytes);
        let Ok(mut state) = self.inner.lock() else {
            return false;
        };
        if state.closed {
            return false;
        }
        if state.push_overload_error(id, mode) {
            drop(state);
            self.notify_consumer();
        }
        true
    }

    fn try_push_recoverable_error(&self, id: Value, mode: FramingMode, code: i64, message: String) -> bool {
        let notify = {
            let Ok(mut state) = self.inner.lock() else {
                return false;
            };
            if state.closed {
                return false;
            }
            if state.frames.len() < self.max_frames {
                state.frames.push_back(QueuedFrame::RecoverableError { id, mode, code, message });
                state.peak_frames = state.peak_frames.max(state.frames.len());
                true
            } else {
                state.push_overload_error(id, mode)
            }
        };
        if notify {
            self.notify_consumer();
        }
        true
    }

    fn push_terminal(&self, event: TerminalEvent) {
        let notify = {
            let Ok(mut state) = self.inner.lock() else {
                return;
            };
            if !state.closed && state.terminal.is_none() {
                state.terminal = Some(event);
                true
            } else {
                false
            }
        };
        if notify {
            self.notify_consumer();
        }
    }

    fn mark_reader_done(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.reader_done = true;
        }
        self.notify_consumer();
    }

    fn close_and_clear(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.closed = true;
            state.frames.clear();
            state.overload_errors.clear();
            state.terminal = None;
            state.queued_bytes = 0;
        }
        self.notify_consumer();
    }

    fn pop_next(&self, wake_rx: &mpsc::Receiver<()>) -> Option<PoppedItem> {
        loop {
            {
                let Ok(mut state) = self.inner.lock() else {
                    return None;
                };
                if state.closed {
                    return None;
                }
                if let Some((id, mode)) = state.overload_errors.pop_front() {
                    return Some(PoppedItem::OverloadError { id, mode });
                }
                if let Some(frame) = state.frames.pop_front() {
                    if let QueuedFrame::Payload { ref bytes, .. } = frame {
                        state.queued_bytes = state.queued_bytes.saturating_sub(bytes.len());
                    }
                    return Some(PoppedItem::Frame(frame));
                }
                if let Some(terminal) = state.terminal.take() {
                    return Some(PoppedItem::Terminal(terminal));
                }
                if state.reader_done {
                    return None;
                }
            }
            if wake_rx.recv().is_err() {
                return None;
            }
        }
    }

    #[cfg(test)]
    pub(super) fn snapshot(&self) -> QueueSnapshot {
        match self.inner.lock() {
            Ok(state) => QueueSnapshot {
                queued_frames: state.frames.len(),
                queued_bytes: state.queued_bytes,
                overload_errors: state.overload_errors.len(),
                peak_frames: state.peak_frames,
                peak_bytes: state.peak_bytes,
                closed: state.closed,
            },
            Err(_) => QueueSnapshot { queued_frames: 0, queued_bytes: 0, overload_errors: 0, peak_frames: 0, peak_bytes: 0, closed: true },
        }
    }
}

struct QueueConsumerGuard<'a>(&'a BoundedFrameQueue);

impl Drop for QueueConsumerGuard<'_> {
    fn drop(&mut self) {
        self.0.close_and_clear();
    }
}

struct QueueReaderGuard<'a>(&'a BoundedFrameQueue);

impl Drop for QueueReaderGuard<'_> {
    fn drop(&mut self) {
        self.0.mark_reader_done();
    }
}

fn sniff_payload_id(bytes: &[u8]) -> Value {
    let prefix = bytes.get(..ID_SNIFF_BYTES).unwrap_or(bytes);
    extract_jsonrpc_id_prefix(prefix)
}

/// Serve MCP JSON-RPC 2.0 requests using a dedicated reader thread so `notifications/cancelled`
/// frames arriving while a compute call is in flight immediately signal the active request's
/// cooperative `AtomicBool` cancel flag (`AUD-13-22`).
///
/// Pending frames between the reader thread and dispatcher are bounded by [`MAX_QUEUED_FRAMES`]
/// and [`MAX_QUEUED_BYTES`].
pub fn serve_concurrent<R: BufRead + Send + 'static, W: Write>(
    reader: R,
    writer: &mut W,
    state: &mut McpServerState,
    max_bytes: usize,
) -> io::Result<()> {
    serve_concurrent_with_limits(reader, writer, state, max_bytes, MAX_QUEUED_FRAMES, MAX_QUEUED_BYTES)
}

/// Serve MCP JSON-RPC 2.0 requests concurrently with explicit per-frame byte, queued frame count,
/// and aggregate queued byte limits clamped to `1..=MAX_REQUEST_BYTES`, `1..=MAX_QUEUED_FRAMES`,
/// and `1..=MAX_QUEUED_BYTES`.
pub fn serve_concurrent_with_limits<R: BufRead + Send + 'static, W: Write>(
    reader: R,
    writer: &mut W,
    state: &mut McpServerState,
    max_bytes: usize,
    max_queued_frames: usize,
    max_queued_bytes: usize,
) -> io::Result<()> {
    let (serve_res, _queue, _reader_thread) = serve_concurrent_inner(reader, writer, state, max_bytes, max_queued_frames, max_queued_bytes)?;
    serve_res
}

pub(super) fn serve_concurrent_inner<R: BufRead + Send + 'static, W: Write>(
    mut reader: R,
    writer: &mut W,
    state: &mut McpServerState,
    max_bytes: usize,
    max_queued_frames: usize,
    max_queued_bytes: usize,
) -> io::Result<(io::Result<()>, Arc<BoundedFrameQueue>, std::thread::JoinHandle<()>)> {
    let effective_max = max_bytes.clamp_or_lo(1, MAX_REQUEST_BYTES);
    let effective_max_frames = max_queued_frames.clamp_or_lo(1, MAX_QUEUED_FRAMES);
    let effective_max_bytes = max_queued_bytes.clamp_or_lo(1, MAX_QUEUED_BYTES);
    let cancel_registry = state.cancellation_registry();
    let (queue, wake_rx) = BoundedFrameQueue::new(effective_max_frames, effective_max_bytes);
    let queue = Arc::new(queue);
    let reader_queue = Arc::clone(&queue);

    let reader_thread = std::thread::Builder::new().name(String::from("mcp-stdio-reader")).spawn(move || {
        let _reader_guard = QueueReaderGuard(&reader_queue);
        let mut last_mode = FramingMode::Newline;
        loop {
            if reader_queue.is_closed() {
                break;
            }
            match read_next_frame(&mut reader, effective_max, last_mode) {
                Ok(NextFrame::Eof) => {
                    reader_queue.push_terminal(TerminalEvent::Eof);
                    break;
                }
                Ok(NextFrame::Payload { bytes, mode }) => {
                    last_mode = mode;
                    if intercept_cancellation_frame(&bytes, &cancel_registry) {
                        continue;
                    }
                    if !reader_queue.try_push_payload(bytes, mode) {
                        break;
                    }
                }
                Ok(NextFrame::RecoverableError { id, mode, code, message }) => {
                    last_mode = mode;
                    if !reader_queue.try_push_recoverable_error(id, mode, code, message) {
                        break;
                    }
                }
                Ok(NextFrame::FatalError { id, mode, code, message }) => {
                    reader_queue.push_terminal(TerminalEvent::FatalError { id, mode, code, message });
                    break;
                }
                Err(err) => {
                    reader_queue.push_terminal(TerminalEvent::IoError(err));
                    break;
                }
            }
        }
    })?;

    let serve_result = (|| -> io::Result<()> {
        let _consumer_guard = QueueConsumerGuard(&queue);
        while let Some(item) = queue.pop_next(&wake_rx) {
            match item {
                PoppedItem::OverloadError { id, mode } => {
                    let resp = JsonRpcResponse::err(id, ERR_SERVER_BUSY, "server busy: pending request queue limit exceeded", None);
                    write_response(writer, &resp, mode)?;
                }
                PoppedItem::Frame(QueuedFrame::Payload { bytes, mode }) => {
                    dispatch_and_write_payload(&bytes, mode, writer, state)?;
                }
                PoppedItem::Frame(QueuedFrame::RecoverableError { id, mode, code, message }) => {
                    let resp = JsonRpcResponse::err(id, code, message, None);
                    write_response(writer, &resp, mode)?;
                }
                PoppedItem::Terminal(TerminalEvent::Eof) => return Ok(()),
                PoppedItem::Terminal(TerminalEvent::FatalError { id, mode, code, message }) => {
                    let resp = JsonRpcResponse::err(id, code, message, None);
                    write_response(writer, &resp, mode)?;
                    return Ok(());
                }
                PoppedItem::Terminal(TerminalEvent::IoError(err)) => return Err(err),
            }
        }
        Ok(())
    })();

    Ok((serve_result, queue, reader_thread))
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else {
        return true;
    };
    let mut offset = 0usize;
    while let Some(rel) = haystack.get(offset..).and_then(|slice| slice.iter().position(|&b| b == first)) {
        let start = offset.saturating_add(rel).saturating_add(1);
        if haystack.get(start..start.saturating_add(rest.len())) == Some(rest) {
            return true;
        }
        offset = start;
    }
    false
}

fn intercept_cancellation_frame(bytes: &[u8], cancel_registry: &crate::tools::CancellationRegistry) -> bool {
    // Fast byte pre-check (`CB-471`): avoid parsing every inbound JSON-RPC payload twice when it
    // cannot possibly be a `notifications/cancelled` notification.
    if !contains_subslice(bytes, b"notifications/cancelled") && !contains_subslice(bytes, b"notifications\\/cancelled") {
        return false;
    }
    let Ok(val) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    match val {
        Value::Object(ref obj) => {
            if obj.get("id").is_none()
                && obj.get("method").and_then(Value::as_str) == Some("notifications/cancelled")
                && let Some(params) = obj.get("params")
            {
                if let Some(target_id) = extract_cancelled_request_id(params) {
                    let _ = cancel_registry.cancel(target_id);
                }
                return true;
            }
            false
        }
        Value::Array(ref items) => {
            for item in items {
                if let Some(obj) = item.as_object()
                    && obj.get("id").is_none()
                    && obj.get("method").and_then(Value::as_str) == Some("notifications/cancelled")
                    && let Some(params) = obj.get("params")
                    && let Some(target_id) = extract_cancelled_request_id(params)
                {
                    let _ = cancel_registry.cancel(target_id);
                }
            }
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{BoundedFrameQueue, FramingMode, MAX_QUEUED_FRAMES};

    fn pending_overload_ids(queue: &BoundedFrameQueue) -> Vec<Value> {
        queue.inner.lock().map(|state| state.overload_errors.iter().map(|(id, _)| id.clone()).collect()).unwrap_or_default()
    }

    fn frame(value: &Value) -> Vec<u8> {
        serde_json::to_vec(value).unwrap_or_default()
    }

    #[test]
    fn full_queue_answers_unsniffable_and_overflowing_frames_with_coalesced_null_id_busy() {
        // CB-1126: a full queue used to drop batch arrays (no sniffable top-level id) and every
        // frame past the overload-error cap with no reply at all.
        let (queue, _wake_rx) = BoundedFrameQueue::new(1, 1 << 20);
        assert!(queue.try_push_payload(frame(&json!({ "jsonrpc": "2.0", "id": 0, "method": "ping" })), FramingMode::Newline));

        let batch = json!([{ "jsonrpc": "2.0", "id": 5, "method": "ping" }]);
        assert!(queue.try_push_payload(frame(&batch), FramingMode::Newline));
        assert_eq!(pending_overload_ids(&queue), [Value::Null], "dropped batch array must get a null-id busy error");
        assert!(queue.try_push_payload(frame(&batch), FramingMode::Newline));
        assert_eq!(pending_overload_ids(&queue).len(), 1, "consecutive null-id busy errors coalesce");

        for id in 1..MAX_QUEUED_FRAMES {
            assert!(queue.try_push_payload(frame(&json!({ "jsonrpc": "2.0", "id": id, "method": "ping" })), FramingMode::Newline));
        }
        assert_eq!(pending_overload_ids(&queue).len(), MAX_QUEUED_FRAMES);
        for id in [1_000, 1_001, 1_002] {
            assert!(queue.try_push_payload(frame(&json!({ "jsonrpc": "2.0", "id": id, "method": "ping" })), FramingMode::Newline));
        }
        let pending = pending_overload_ids(&queue);
        assert_eq!(pending.len(), MAX_QUEUED_FRAMES + 1, "drops past the cap coalesce into one bounded entry");
        assert_eq!(pending.last(), Some(&Value::Null), "drops past the cap must still be answered");
    }

    #[test]
    fn try_push_recoverable_error_respects_capacity_and_closed_state() {
        use super::{PoppedItem, QueuedFrame};

        let (queue, wake_rx) = BoundedFrameQueue::new(2, 1 << 20);
        // Open queue below capacity enqueues a RecoverableError frame.
        assert!(queue.try_push_recoverable_error(json!(1), FramingMode::Newline, -32600, String::from("bad req")));
        assert!(queue.try_push_recoverable_error(json!(2), FramingMode::Newline, -32600, String::from("bad req 2")));
        assert!(pending_overload_ids(&queue).is_empty(), "within capacity must not spill to overload");

        // At exact capacity (`len == max_frames`), recoverable error must spill to overload instead of exceeding max_frames.
        assert!(queue.try_push_recoverable_error(json!(3), FramingMode::Newline, -32600, String::from("overflow")));
        assert_eq!(pending_overload_ids(&queue), [json!(3)], "full queue must record overload error");

        // Overload errors drain before queued frames, then the two recoverable errors follow.
        assert!(matches!(queue.pop_next(&wake_rx), Some(PoppedItem::OverloadError { ref id, .. }) if id == &json!(3)));
        assert!(matches!(
            queue.pop_next(&wake_rx),
            Some(PoppedItem::Frame(QueuedFrame::RecoverableError { ref id, code: -32600, .. })) if id == &json!(1)
        ));
        assert!(matches!(
            queue.pop_next(&wake_rx),
            Some(PoppedItem::Frame(QueuedFrame::RecoverableError { ref id, code: -32600, .. })) if id == &json!(2)
        ));

        // Closed queue must reject new recoverable errors and return false.
        queue.close_and_clear();
        assert!(!queue.try_push_recoverable_error(json!(4), FramingMode::Newline, -32600, String::from("after close")));
    }

    #[test]
    fn push_terminal_records_only_first_event_and_ignores_closed_queue() {
        use super::{PoppedItem, TerminalEvent};

        let (queue, wake_rx) = BoundedFrameQueue::new(2, 1 << 20);
        queue.push_terminal(TerminalEvent::Eof);
        // Second terminal event on an open queue must not overwrite the first.
        queue.push_terminal(TerminalEvent::FatalError {
            id: Value::Null,
            mode: FramingMode::Newline,
            code: -32700,
            message: String::from("should not overwrite"),
        });
        {
            let guard = queue.inner.lock().expect("queue lock");
            assert!(matches!(guard.terminal, Some(TerminalEvent::Eof)), "open queue must store first terminal event without overwriting");
        }
        assert!(matches!(queue.pop_next(&wake_rx), Some(PoppedItem::Terminal(TerminalEvent::Eof))));

        // Closed queue with `terminal == None` must ignore `push_terminal`.
        let (closed_queue, _closed_rx) = BoundedFrameQueue::new(2, 1 << 20);
        closed_queue.close_and_clear();
        closed_queue.push_terminal(TerminalEvent::Eof);
        let has_terminal = closed_queue.inner.lock().map(|s| s.terminal.is_some()).unwrap_or(true);
        assert!(!has_terminal, "closed queue must not accept terminal events");
    }
}
