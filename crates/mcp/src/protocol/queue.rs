//! Bounded concurrent stdio frame queue and cooperative cancellation interception.

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use curvebook_math::SafeClamp;
use curvebook_platform::sync::Mutex;
use serde_json::{Value, json};

use super::framing::{NextFrame, extract_jsonrpc_id_prefix, read_next_frame, write_response};
use super::{
    ERR_SERVER_BUSY, FramingMode, ID_SNIFF_BYTES, JsonRpcResponse, MAX_QUEUED_BYTES, MAX_QUEUED_FRAMES, MAX_REQUEST_BYTES,
    dispatch_and_write_payload, extract_cancelled_request_id, stamp_v2_result_type,
};
use crate::tools::McpServerState;

/// Bounded capacity for serialized frames queued to the synchronized stdout writer thread.
const OUTBOX_CAPACITY: usize = 64;

enum OutboundItem {
    RawBytes(Vec<u8>),
    Shutdown,
}

/// Buffers one complete framed response and submits it atomically to the writer thread on `flush()`,
/// guaranteeing zero interleaved bytes between reader-thread fast-path replies and dispatcher replies.
struct OutboxWriter {
    tx: mpsc::SyncSender<OutboundItem>,
    buf: Vec<u8>,
}

impl OutboxWriter {
    fn new(tx: mpsc::SyncSender<OutboundItem>) -> Self {
        Self { tx, buf: Vec::new() }
    }
}

impl Write for OutboxWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let bytes = std::mem::take(&mut self.buf);
        self.tx.send(OutboundItem::RawBytes(bytes)).map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "mcp stdout writer closed"))
    }
}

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
/// frames immediately signal the active request's cooperative `AtomicBool` cancel flag (`AUD-13-22`)
/// and stateless `ping` requests reply immediately over a synchronized stdout writer even while the
/// dispatcher is blocked in a long handler.
///
/// Pending frames between the reader thread and dispatcher are bounded by [`MAX_QUEUED_FRAMES`]
/// and [`MAX_QUEUED_BYTES`].
pub fn serve_concurrent<R: BufRead + Send + 'static, W: Write + Send>(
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
pub fn serve_concurrent_with_limits<R: BufRead + Send + 'static, W: Write + Send>(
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

pub(super) fn serve_concurrent_inner<R: BufRead + Send + 'static, W: Write + Send>(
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
    let (out_tx, out_rx) = mpsc::sync_channel::<OutboundItem>(OUTBOX_CAPACITY);
    let reader_out_tx = out_tx.clone();
    let use_v2_envelope = Arc::new(AtomicBool::new(state.is_v2_discovered() && !state.is_initialized()));
    let reader_v2_envelope = Arc::clone(&use_v2_envelope);

    let reader_thread = std::thread::Builder::new().name(String::from("mcp-stdio-reader")).spawn(move || {
        let _reader_guard = QueueReaderGuard(&reader_queue);
        let mut reader_outbox = OutboxWriter::new(reader_out_tx);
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
                    if let Some(resp) = try_fast_path_ping(&bytes, reader_v2_envelope.load(Ordering::Acquire)) {
                        if write_response(&mut reader_outbox, &resp, mode).is_err() {
                            break;
                        }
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

    let serve_result = std::thread::scope(|scope| -> io::Result<io::Result<()>> {
        let writer_queue = Arc::clone(&queue);
        let writer_handle = match std::thread::Builder::new().name(String::from("mcp-stdio-writer")).spawn_scoped(scope, move || -> io::Result<()> {
            while let Ok(item) = out_rx.recv() {
                match item {
                    OutboundItem::RawBytes(bytes) => {
                        if let Err(err) = writer.write_all(&bytes).and_then(|()| writer.flush()) {
                            writer_queue.close_and_clear();
                            return Err(err);
                        }
                    }
                    OutboundItem::Shutdown => break,
                }
            }
            Ok(())
        }) {
            Ok(handle) => handle,
            Err(err) => {
                queue.close_and_clear();
                return Err(err);
            }
        };

        let dispatch_result = (|| -> io::Result<()> {
            let _consumer_guard = QueueConsumerGuard(&queue);
            let mut dispatch_writer = OutboxWriter::new(out_tx.clone());
            while let Some(item) = queue.pop_next(&wake_rx) {
                match item {
                    PoppedItem::OverloadError { id, mode } => {
                        let resp = JsonRpcResponse::err(id, ERR_SERVER_BUSY, "server busy: pending request queue limit exceeded", None);
                        write_response(&mut dispatch_writer, &resp, mode)?;
                    }
                    PoppedItem::Frame(QueuedFrame::Payload { bytes, mode }) => {
                        dispatch_and_write_payload(&bytes, mode, &mut dispatch_writer, state)?;
                        use_v2_envelope.store(state.is_v2_discovered() && !state.is_initialized(), Ordering::Release);
                    }
                    PoppedItem::Frame(QueuedFrame::RecoverableError { id, mode, code, message }) => {
                        let resp = JsonRpcResponse::err(id, code, message, None);
                        write_response(&mut dispatch_writer, &resp, mode)?;
                    }
                    PoppedItem::Terminal(TerminalEvent::Eof) => return Ok(()),
                    PoppedItem::Terminal(TerminalEvent::FatalError { id, mode, code, message }) => {
                        let resp = JsonRpcResponse::err(id, code, message, None);
                        write_response(&mut dispatch_writer, &resp, mode)?;
                        return Ok(());
                    }
                    PoppedItem::Terminal(TerminalEvent::IoError(err)) => return Err(err),
                }
            }
            Ok(())
        })();

        let _ = out_tx.send(OutboundItem::Shutdown);
        drop(out_tx);
        let writer_result = writer_handle.join().unwrap_or_else(|_| Err(io::Error::other("mcp stdout writer thread panicked")));
        Ok(match (writer_result, dispatch_result) {
            (Err(writer_err), _) => Err(writer_err),
            (Ok(()), dispatch_res) => dispatch_res,
        })
    })?;

    Ok((serve_result, queue, reader_thread))
}

/// Build an immediate stateless `ping` reply on the reader thread when `bytes` is a valid single
/// JSON-RPC 2.0 `ping` request without per-request `_meta` protocol headers (which fall through
/// to the dispatcher for `_meta` validation).
fn try_fast_path_ping(bytes: &[u8], use_v2_envelope: bool) -> Option<JsonRpcResponse> {
    if !contains_subslice(bytes, b"\"ping\"") {
        return None;
    }
    let val = serde_json::from_slice::<Value>(bytes).ok()?;
    let obj = val.as_object()?;
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || obj.get("method").and_then(Value::as_str) != Some("ping") {
        return None;
    }
    let id = match obj.get("id")? {
        v @ (Value::Null | Value::String(_) | Value::Number(_)) => v.clone(),
        _ => return None,
    };
    match obj.get("params") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) if !map.contains_key("_meta") => {}
        _ => return None,
    }
    Some(stamp_v2_result_type(JsonRpcResponse::ok(id, json!({})), use_v2_envelope))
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

    #[test]
    fn ping_fast_path_replies_immediately_while_dispatcher_is_blocked_preserving_framing() {
        use std::collections::VecDeque;
        use std::io::{self, BufReader, Read, Write};
        use std::sync::mpsc;
        use std::time::Duration;

        struct ChannelReader {
            rx: mpsc::Receiver<Vec<u8>>,
            buf: VecDeque<u8>,
        }
        impl Read for ChannelReader {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                while self.buf.is_empty() {
                    match self.rx.recv() {
                        Ok(chunk) if !chunk.is_empty() => self.buf.extend(chunk),
                        Ok(_) => continue,
                        Err(_) => return Ok(0),
                    }
                }
                let n = out.len().min(self.buf.len());
                for dst in &mut out[..n] {
                    *dst = self.buf.pop_front().unwrap_or(0);
                }
                Ok(n)
            }
        }

        struct ChannelWriter {
            tx: mpsc::Sender<Vec<u8>>,
            pending: Vec<u8>,
        }
        impl Write for ChannelWriter {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.pending.extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                if !self.pending.is_empty() {
                    let chunk = std::mem::take(&mut self.pending);
                    let _ = self.tx.send(chunk);
                }
                Ok(())
            }
        }

        struct BlockingHost {
            started: Option<mpsc::Sender<()>>,
            release: mpsc::Receiver<()>,
        }
        impl crate::tools::GuiSessionHost for BlockingHost {
            fn call_gui(&mut self, _method: &str, _params: Value) -> Result<Value, curvebook_engine::EngineError> {
                if let Some(tx) = self.started.take() {
                    let _ = tx.send(());
                }
                let _ = self.release.recv_timeout(Duration::from_secs(5));
                Ok(json!({ "ok": true }))
            }
        }

        let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
        let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();

        let mut state = crate::tools::McpServerState::with_gui_host(Box::new(BlockingHost { started: Some(started_tx), release: release_rx }));

        let client = std::thread::spawn(move || {
            // 1. Block the dispatcher inside a long-running tool call.
            let blocking_req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "ui_inspect", "arguments": {} } });
            let _ = in_tx.send(format!("{blocking_req}\n").into_bytes());
            assert!(started_rx.recv_timeout(Duration::from_secs(5)).is_ok(), "blocking request did not enter handler");

            // 2. While dispatcher is still blocked, send a newline-framed ping and verify immediate reply.
            let nl_ping = json!({ "jsonrpc": "2.0", "id": "p-nl", "method": "ping" });
            let _ = in_tx.send(format!("{nl_ping}\n").into_bytes());
            let nl_raw = out_rx.recv_timeout(Duration::from_secs(2)).expect("newline ping must reply while dispatcher is blocked");
            let nl_text = String::from_utf8(nl_raw).expect("utf8 newline ping");
            assert!(nl_text.ends_with('\n') && !nl_text.starts_with("Content-Length:"), "must preserve Newline framing: {nl_text:?}");
            let nl_val: Value = serde_json::from_str(nl_text.trim()).expect("valid json newline ping");
            assert_eq!(nl_val["id"], json!("p-nl"));
            assert_eq!(nl_val["result"], json!({}));

            // 3. While dispatcher is STILL blocked, send a Content-Length-framed ping and verify immediate reply.
            let cl_body = r#"{"jsonrpc":"2.0","id":"p-cl","method":"ping"}"#;
            let cl_frame = format!("Content-Length: {}\r\n\r\n{cl_body}", cl_body.len());
            let _ = in_tx.send(cl_frame.into_bytes());
            let cl_raw = out_rx.recv_timeout(Duration::from_secs(2)).expect("Content-Length ping must reply while dispatcher is blocked");
            let cl_text = String::from_utf8(cl_raw).expect("utf8 cl ping");
            let (hdr, body) = cl_text.split_once("\r\n\r\n").expect("must preserve Content-Length framing");
            let declared_len: usize = hdr.strip_prefix("Content-Length: ").expect("Content-Length header").trim().parse().expect("len");
            assert_eq!(declared_len, body.len());
            let cl_val: Value = serde_json::from_str(body).expect("valid json cl ping");
            assert_eq!(cl_val["id"], json!("p-cl"));
            assert_eq!(cl_val["result"], json!({}));

            // 4. Release the blocked dispatcher and verify its reply arrives cleanly afterwards.
            let _ = release_tx.send(());
            drop(in_tx);
            let done_raw = out_rx.recv_timeout(Duration::from_secs(2)).expect("blocked request reply after release");
            let done_val: Value = serde_json::from_slice(&done_raw).expect("valid json blocked request reply");
            assert_eq!(done_val["id"], json!(1));
            assert_eq!(done_val["result"]["isError"], json!(false));
        });

        let mut writer = ChannelWriter { tx: out_tx, pending: Vec::new() };
        let (serve_res, _queue, reader_handle) = super::serve_concurrent_inner(
            BufReader::new(ChannelReader { rx: in_rx, buf: VecDeque::new() }),
            &mut writer,
            &mut state,
            super::MAX_REQUEST_BYTES,
            super::MAX_QUEUED_FRAMES,
            super::MAX_QUEUED_BYTES,
        )
        .expect("spawn concurrent server");
        serve_res.expect("serve_concurrent_inner clean completion");
        client.join().expect("client thread");
        reader_handle.join().expect("reader thread");
    }
}
