//! Bounded newline-delimited control frame readers with idle, wall-clock, shutdown, and eviction checks.

use std::io::{self, BufRead};
use std::sync::atomic::{AtomicBool, Ordering};

use super::limits::{CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_LINE_READ_DEADLINE, MAX_CONTROL_LINE_BYTES, OVERSIZED_READER_DRAIN_WINDOW};

/// Outcome of reading one bounded newline-delimited control frame while observing shutdown and deadlines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlLineReadStatus {
    Line(Vec<u8>),
    Eof,
    Oversized,
    IdleTimeout,
    Shutdown,
}

/// Read one bounded newline-terminated control frame while observing `shutdown`, idle timeout
/// ([`CONTROL_CLIENT_IDLE_TIMEOUT`]), and a hard per-line wall-clock deadline ([`CONTROL_LINE_READ_DEADLINE`]).
///
/// # Errors
/// Propagates underlying non-timeout `BufRead` errors.
pub fn read_bounded_control_line_with_shutdown<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    shutdown: &std::sync::atomic::AtomicBool,
) -> io::Result<ControlLineReadStatus> {
    read_bounded_control_line_with_deadlines(reader, max_bytes, CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_LINE_READ_DEADLINE, shutdown)
}

/// Read one bounded newline-terminated control frame with explicit `idle_timeout` (before the first byte)
/// and `line_deadline` (total wall-clock budget once the first byte of the line arrives).
///
/// # Errors
/// Propagates underlying non-timeout `BufRead` errors.
pub fn read_bounded_control_line_with_deadlines<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    idle_timeout: std::time::Duration,
    line_deadline: std::time::Duration,
    shutdown: &AtomicBool,
) -> io::Result<ControlLineReadStatus> {
    read_bounded_control_line_with_eviction(reader, max_bytes, idle_timeout, line_deadline, None, shutdown, None)
}

/// Read one bounded newline-terminated control frame with explicit `idle_timeout`, `line_deadline`,
/// optional connection-wide `hard_deadline`, `shutdown`, and optional per-slot `evicted` flag.
///
/// # Errors
/// Propagates underlying non-timeout `BufRead` errors.
pub fn read_bounded_control_line_with_eviction<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    idle_timeout: std::time::Duration,
    line_deadline: std::time::Duration,
    hard_deadline: Option<std::time::Instant>,
    shutdown: &AtomicBool,
    evicted: Option<&AtomicBool>,
) -> io::Result<ControlLineReadStatus> {
    read_bounded_control_line_core(reader, max_bytes, Some(BoundedLineTimeout { idle_timeout, line_deadline, hard_deadline, shutdown, evicted }))
}

struct BoundedLineTimeout<'a> {
    idle_timeout: std::time::Duration,
    line_deadline: std::time::Duration,
    hard_deadline: Option<std::time::Instant>,
    shutdown: &'a AtomicBool,
    evicted: Option<&'a AtomicBool>,
}

fn read_bounded_control_line_core<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
    timeout: Option<BoundedLineTimeout<'_>>,
) -> io::Result<ControlLineReadStatus> {
    use std::time::Instant;

    let mut line = Vec::new();
    let idle_start = Instant::now();
    let mut line_start: Option<Instant> = None;
    loop {
        if let Some(ref t) = timeout {
            if t.shutdown.load(Ordering::Acquire) || t.evicted.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Ok(ControlLineReadStatus::Shutdown);
            }
            if t.hard_deadline.is_some_and(|d| Instant::now() >= d)
                || has_control_line_deadline_expired(idle_start, line_start, t.idle_timeout, t.line_deadline)
            {
                return Ok(ControlLineReadStatus::IdleTimeout);
            }
        }
        match reader.fill_buf() {
            Ok([]) => {
                return Ok(if line.is_empty() { ControlLineReadStatus::Eof } else { ControlLineReadStatus::Line(line) });
            }
            Ok(avail) => {
                let started = *line_start.get_or_insert_with(Instant::now);
                if let Some(newline_pos) = avail.iter().position(|&b| b == b'\n') {
                    let take = newline_pos + 1;
                    if line.len().saturating_add(take) > max_bytes {
                        return Ok(ControlLineReadStatus::Oversized);
                    }
                    let Some(slice) = avail.get(..take) else {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "line take slice out of bounds"));
                    };
                    line.extend_from_slice(slice);
                    reader.consume(take);
                    return Ok(ControlLineReadStatus::Line(line));
                }
                if line.len().saturating_add(avail.len()) > max_bytes {
                    return Ok(ControlLineReadStatus::Oversized);
                }
                line.extend_from_slice(avail);
                let consumed = avail.len();
                reader.consume(consumed);
                if let Some(ref t) = timeout
                    && (started.elapsed() >= t.line_deadline || t.hard_deadline.is_some_and(|d| Instant::now() >= d))
                {
                    return Ok(ControlLineReadStatus::IdleTimeout);
                }
            }
            Err(err) if matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                let Some(ref t) = timeout else {
                    return Err(err);
                };
                if t.shutdown.load(Ordering::Acquire) || t.evicted.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                    return Ok(ControlLineReadStatus::Shutdown);
                }
                if t.hard_deadline.is_some_and(|d| Instant::now() >= d)
                    || has_control_line_deadline_expired(idle_start, line_start, t.idle_timeout, t.line_deadline)
                {
                    return Ok(ControlLineReadStatus::IdleTimeout);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

fn has_control_line_deadline_expired(
    idle_start: std::time::Instant,
    line_start: Option<std::time::Instant>,
    idle_timeout: std::time::Duration,
    line_deadline: std::time::Duration,
) -> bool {
    match line_start {
        Some(started) => started.elapsed() >= line_deadline,
        None => idle_start.elapsed() >= idle_timeout,
    }
}

/// Briefly drain remaining bytes of an oversized control frame so the peer can observe the error response cleanly.
pub fn drain_oversized_control_reader_briefly<R: BufRead>(reader: &mut R) {
    let deadline = std::time::Instant::now() + OVERSIZED_READER_DRAIN_WINDOW;
    let mut drained = 0usize;
    while drained <= MAX_CONTROL_LINE_BYTES && std::time::Instant::now() < deadline {
        match reader.fill_buf() {
            Ok([]) | Err(_) => break,
            Ok(avail) => {
                if let Some(nl_pos) = avail.iter().position(|&b| b == b'\n') {
                    reader.consume(nl_pos + 1);
                    break;
                }
                let n = avail.len();
                drained = drained.saturating_add(n);
                reader.consume(n);
            }
        }
    }
}

pub(super) fn read_bounded_control_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<Option<Vec<u8>>> {
    match read_bounded_control_line_core(reader, max_bytes, None)? {
        ControlLineReadStatus::Line(bytes) => Ok(Some(bytes)),
        ControlLineReadStatus::Eof | ControlLineReadStatus::Shutdown | ControlLineReadStatus::IdleTimeout => Ok(None),
        ControlLineReadStatus::Oversized => Err(io::Error::new(io::ErrorKind::InvalidData, format!("control line exceeds {max_bytes} bytes"))),
    }
}
