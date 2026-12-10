//! Wire framing reader/writer (`Content-Length` and newline-delimited JSON-RPC) with bounded
//! draining and best-effort `"id"` extraction on oversized frames.

use std::io::{self, BufRead, Write};

use curvebook_engine::services::{BoundedVecWriter, serialized_json_len_bounded};
use curvebook_math::SafeClamp;
use serde_json::Value;

use super::{
    ERR_INTERNAL_ERROR, ERR_INVALID_REQUEST, ERR_PARSE_ERROR, FramingMode, ID_SNIFF_BYTES, JsonRpcResponse, MAX_DRAIN_BYTES, MAX_HEADER_COUNT,
    MAX_HEADER_LINE_BYTES, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES,
};

/// Bounded chunk size used when reading `Content-Length` bodies without pre-allocating huge buffers.
const READ_CHUNK_BYTES: usize = 8 * 1024;

enum ReadLineOutcome {
    Line(Vec<u8>),
    Eof(Vec<u8>),
    TooLong { id: Value, looks_like_header: bool },
    DrainLimitExceeded,
}

pub(super) enum NextFrame {
    Payload { bytes: Vec<u8>, mode: FramingMode },
    RecoverableError { id: Value, mode: FramingMode, code: i64, message: String },
    FatalError { id: Value, mode: FramingMode, code: i64, message: String },
    Eof,
}

pub(super) fn read_next_frame<R: BufRead>(reader: &mut R, max_bytes: usize, fallback_mode: FramingMode) -> io::Result<NextFrame> {
    let effective_max = max_bytes.clamp_or_lo(1, MAX_REQUEST_BYTES);
    let Some(first_byte) = skip_leading_ascii_whitespace(reader)? else {
        return Ok(NextFrame::Eof);
    };

    if first_byte == b'{' || first_byte == b'[' {
        return read_json_newline_frame(reader, effective_max);
    }

    match read_line_bytes(reader, MAX_HEADER_LINE_BYTES)? {
        ReadLineOutcome::Eof(first_line) if is_ascii_blank(&first_line) => Ok(NextFrame::Eof),
        ReadLineOutcome::Line(first_line) | ReadLineOutcome::Eof(first_line) => {
            if looks_like_header_line(&first_line) {
                return read_content_length_frame(reader, first_line, effective_max);
            }
            if first_line.len() > effective_max {
                return Ok(NextFrame::RecoverableError {
                    id: Value::Null,
                    mode: FramingMode::Newline,
                    code: ERR_INVALID_REQUEST,
                    message: format!("line exceeds maximum request size of {effective_max} bytes"),
                });
            }
            Ok(NextFrame::Payload { bytes: first_line, mode: fallback_or_newline(fallback_mode) })
        }
        ReadLineOutcome::TooLong { looks_like_header: true, .. } => Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::ContentLength,
            code: ERR_INVALID_REQUEST,
            message: format!("header line exceeds maximum {MAX_HEADER_LINE_BYTES} bytes"),
        }),
        ReadLineOutcome::TooLong { id, looks_like_header: false } => Ok(NextFrame::RecoverableError {
            id,
            mode: FramingMode::Newline,
            code: ERR_INVALID_REQUEST,
            message: format!("line exceeds maximum request size of {} bytes", effective_max.min(MAX_HEADER_LINE_BYTES)),
        }),
        ReadLineOutcome::DrainLimitExceeded => Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::ContentLength,
            code: ERR_INVALID_REQUEST,
            message: format!("oversized header/newline frame exceeds maximum drain ceiling of {MAX_DRAIN_BYTES} bytes"),
        }),
    }
}

fn fallback_or_newline(last_mode: FramingMode) -> FramingMode {
    let _ = last_mode;
    FramingMode::Newline
}

fn skip_leading_ascii_whitespace<R: BufRead>(reader: &mut R) -> io::Result<Option<u8>> {
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(None);
        }
        if let Some((pos, &first)) = avail.iter().enumerate().find(|(_, b)| !b.is_ascii_whitespace()) {
            reader.consume(pos);
            return Ok(Some(first));
        }
        let n = avail.len();
        reader.consume(n);
    }
}

fn read_json_newline_frame<R: BufRead>(reader: &mut R, effective_max: usize) -> io::Result<NextFrame> {
    match read_line_bytes(reader, effective_max)? {
        ReadLineOutcome::Line(bytes) | ReadLineOutcome::Eof(bytes) => Ok(NextFrame::Payload { bytes, mode: FramingMode::Newline }),
        ReadLineOutcome::TooLong { id, .. } => Ok(NextFrame::RecoverableError {
            id,
            mode: FramingMode::Newline,
            code: ERR_INVALID_REQUEST,
            message: format!("line exceeds maximum request size of {effective_max} bytes"),
        }),
        ReadLineOutcome::DrainLimitExceeded => Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::Newline,
            code: ERR_INVALID_REQUEST,
            message: format!("oversized newline frame exceeds maximum drain ceiling of {MAX_DRAIN_BYTES} bytes"),
        }),
    }
}

fn read_content_length_frame<R: BufRead>(reader: &mut R, first_line: Vec<u8>, max_bytes: usize) -> io::Result<NextFrame> {
    let mut header_lines = vec![first_line];
    let mut terminated_cleanly = false;

    while header_lines.len() <= MAX_HEADER_COUNT {
        match read_line_bytes(reader, MAX_HEADER_LINE_BYTES)? {
            ReadLineOutcome::TooLong { .. } | ReadLineOutcome::DrainLimitExceeded => {
                return Ok(NextFrame::FatalError {
                    id: Value::Null,
                    mode: FramingMode::ContentLength,
                    code: ERR_INVALID_REQUEST,
                    message: format!("header line exceeds maximum {MAX_HEADER_LINE_BYTES} bytes"),
                });
            }
            ReadLineOutcome::Eof(tail) => {
                if is_ascii_blank(&tail) {
                    break;
                }
                return Ok(NextFrame::FatalError {
                    id: Value::Null,
                    mode: FramingMode::ContentLength,
                    code: ERR_PARSE_ERROR,
                    message: String::from("unexpected EOF while reading framing headers"),
                });
            }
            ReadLineOutcome::Line(line) => {
                if is_header_terminator(&line) {
                    terminated_cleanly = true;
                    break;
                }
                header_lines.push(line);
            }
        }
    }

    if !terminated_cleanly {
        return Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::ContentLength,
            code: ERR_INVALID_REQUEST,
            message: String::from("framing header block missing blank separator or exceeded header cap"),
        });
    }

    let content_length = match parse_headers_content_length(&header_lines, max_bytes) {
        Ok(len) => len,
        Err((code, message)) => {
            return Ok(NextFrame::FatalError { id: Value::Null, mode: FramingMode::ContentLength, code, message });
        }
    };

    if content_length > MAX_DRAIN_BYTES {
        return Ok(NextFrame::FatalError {
            id: Value::Null,
            mode: FramingMode::ContentLength,
            code: ERR_INVALID_REQUEST,
            message: format!("Content-Length {content_length} exceeds maximum {max_bytes} bytes (and drain limit {MAX_DRAIN_BYTES} bytes)"),
        });
    }

    if content_length > max_bytes {
        return drain_oversized_content_length_frame(reader, content_length, max_bytes);
    }

    read_exact_body(reader, content_length)
}

fn parse_headers_content_length(header_lines: &[Vec<u8>], max_bytes: usize) -> Result<usize, (i64, String)> {
    let mut content_length: Option<usize> = None;

    for raw in header_lines {
        let line_str = std::str::from_utf8(raw).map_err(|_| (ERR_PARSE_ERROR, String::from("header contains invalid UTF-8")))?;
        let trimmed = line_str.trim_end_matches(['\r', '\n']);
        let Some((name, value)) = trimmed.split_once(':') else {
            return Err((ERR_INVALID_REQUEST, String::from("malformed framing header without ':'")));
        };
        if name.is_empty() || !name.bytes().all(is_http_token_byte) {
            return Err((ERR_INVALID_REQUEST, String::from("invalid framing header name")));
        }
        if name.eq_ignore_ascii_case("content-length") {
            if content_length.is_some() {
                return Err((ERR_INVALID_REQUEST, String::from("duplicate Content-Length header")));
            }
            let parsed = parse_content_length_value(value, max_bytes)?;
            content_length = Some(parsed);
        }
    }

    content_length.ok_or((ERR_INVALID_REQUEST, String::from("missing Content-Length header")))
}

fn parse_content_length_value(raw: &str, max_bytes: usize) -> Result<usize, (i64, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err((ERR_INVALID_REQUEST, String::from("Content-Length must be a non-negative integer")));
    }
    trimmed.parse::<usize>().map_err(|_| (ERR_INVALID_REQUEST, format!("Content-Length exceeds maximum {max_bytes} bytes")))
}

fn read_exact_body<R: BufRead>(reader: &mut R, len: usize) -> io::Result<NextFrame> {
    if len == 0 {
        return Ok(NextFrame::Payload { bytes: Vec::new(), mode: FramingMode::ContentLength });
    }

    let mut body = Vec::new();
    while body.len() < len {
        let remaining = len - body.len();
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(NextFrame::FatalError {
                id: Value::Null,
                mode: FramingMode::ContentLength,
                code: ERR_PARSE_ERROR,
                message: format!("unexpected EOF after {} of {len} Content-Length bytes", body.len()),
            });
        }
        let take = avail.len().min(remaining).min(READ_CHUNK_BYTES);
        let chunk = avail.get(..take).ok_or_else(|| io::Error::other("short fill_buf slice"))?;
        body.extend_from_slice(chunk);
        reader.consume(take);
    }

    Ok(NextFrame::Payload { bytes: body, mode: FramingMode::ContentLength })
}

fn drain_oversized_content_length_frame<R: BufRead>(reader: &mut R, content_length: usize, max_bytes: usize) -> io::Result<NextFrame> {
    let mut drained = 0usize;
    let mut sniff_prefix = Vec::new();
    let sniff_cap = ID_SNIFF_BYTES.min(content_length);

    while drained < content_length {
        let remaining = content_length - drained;
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(NextFrame::FatalError {
                id: extract_jsonrpc_id_prefix(&sniff_prefix),
                mode: FramingMode::ContentLength,
                code: ERR_INVALID_REQUEST,
                message: format!("Content-Length {content_length} exceeds maximum {max_bytes} bytes (unexpected EOF after {drained} bytes)"),
            });
        }
        let take = avail.len().min(remaining).min(READ_CHUNK_BYTES);
        if sniff_prefix.len() < sniff_cap {
            let keep = take.min(sniff_cap - sniff_prefix.len());
            if let Some(chunk) = avail.get(..keep) {
                sniff_prefix.extend_from_slice(chunk);
            }
        }
        reader.consume(take);
        drained += take;
    }

    let id = extract_jsonrpc_id_prefix(&sniff_prefix);
    Ok(NextFrame::RecoverableError {
        id,
        mode: FramingMode::ContentLength,
        code: ERR_INVALID_REQUEST,
        message: format!("Content-Length {content_length} exceeds maximum {max_bytes} bytes"),
    })
}

fn read_line_bytes<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<ReadLineOutcome> {
    let mut buf = Vec::new();
    let sniff_cap = ID_SNIFF_BYTES.min(max_bytes);
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(ReadLineOutcome::Eof(buf));
        }

        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if buf.len().saturating_add(take) > max_bytes {
                if buf.len() < sniff_cap {
                    let keep = take.min(sniff_cap - buf.len());
                    if let Some(chunk) = avail.get(..keep) {
                        buf.extend_from_slice(chunk);
                    }
                }
                reader.consume(take);
                return Ok(ReadLineOutcome::TooLong { id: extract_jsonrpc_id_prefix(&buf), looks_like_header: has_header_name_prefix(&buf) });
            }
            let chunk = avail.get(..take).ok_or_else(|| io::Error::other("short fill_buf line slice"))?;
            buf.extend_from_slice(chunk);
            reader.consume(take);
            return Ok(ReadLineOutcome::Line(buf));
        }

        if buf.len().saturating_add(avail.len()) > max_bytes {
            let avail_len = avail.len();
            if buf.len() < sniff_cap {
                let keep = avail_len.min(sniff_cap - buf.len());
                if let Some(chunk) = avail.get(..keep) {
                    buf.extend_from_slice(chunk);
                }
            }
            reader.consume(avail_len);
            if !drain_until_newline_bounded(reader, MAX_DRAIN_BYTES)? {
                return Ok(ReadLineOutcome::DrainLimitExceeded);
            }
            return Ok(ReadLineOutcome::TooLong { id: extract_jsonrpc_id_prefix(&buf), looks_like_header: has_header_name_prefix(&buf) });
        }

        let take = avail.len();
        buf.extend_from_slice(avail);
        reader.consume(take);
    }
}

fn drain_until_newline_bounded<R: BufRead>(reader: &mut R, max_drain: usize) -> io::Result<bool> {
    let mut drained = 0usize;
    loop {
        let avail = reader.fill_buf()?;
        if avail.is_empty() {
            return Ok(true);
        }
        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if drained.saturating_add(take) > max_drain {
                return Ok(false);
            }
            reader.consume(take);
            return Ok(true);
        }
        let len = avail.len();
        drained = drained.saturating_add(len);
        if drained > max_drain {
            return Ok(false);
        }
        reader.consume(len);
    }
}

pub(super) fn extract_jsonrpc_id_prefix(prefix: &[u8]) -> Value {
    let mut i = skip_ascii_ws(prefix, 0);
    if prefix.get(i).copied() != Some(b'{') {
        return Value::Null;
    }
    i += 1;

    loop {
        i = skip_ascii_ws(prefix, i);
        let Some((key, next_pos)) = scan_json_string(prefix, i) else {
            return Value::Null;
        };
        i = skip_ascii_ws(prefix, next_pos);
        if prefix.get(i).copied() != Some(b':') {
            return Value::Null;
        }
        i = skip_ascii_ws(prefix, i + 1);

        if key == "id" {
            return parse_jsonrpc_id_at(prefix, i);
        }

        let Some(after_val) = skip_json_value(prefix, i) else {
            return Value::Null;
        };
        i = skip_ascii_ws(prefix, after_val);
        if prefix.get(i).copied() != Some(b',') {
            return Value::Null;
        }
        i += 1;
    }
}

fn parse_jsonrpc_id_at(bytes: &[u8], start: usize) -> Value {
    let Some(&first) = bytes.get(start) else {
        return Value::Null;
    };
    match first {
        b'"' => scan_json_string(bytes, start).map_or(Value::Null, |(s, _)| Value::String(s)),
        b'n' => Value::Null,
        b'-' | b'0'..=b'9' => {
            let mut end = start;
            while let Some(&b) = bytes.get(end) {
                if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                    end += 1;
                } else {
                    break;
                }
            }
            if end == bytes.len() {
                return Value::Null;
            }
            let Some(num_bytes) = bytes.get(start..end) else {
                return Value::Null;
            };
            match serde_json::from_slice::<Value>(num_bytes) {
                Ok(v @ Value::Number(_)) => v,
                _ => Value::Null,
            }
        }
        _ => Value::Null,
    }
}

fn skip_ascii_ws(bytes: &[u8], mut pos: usize) -> usize {
    while bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
        pos += 1;
    }
    pos
}

fn scan_json_string(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    if bytes.get(start).copied() != Some(b'"') {
        return None;
    }
    let end = scan_json_string_end(bytes, start)?;
    let slice = bytes.get(start..end)?;
    let s: String = serde_json::from_slice(slice).ok()?;
    Some((s, end))
}

fn scan_json_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start).copied() != Some(b'"') {
        return None;
    }
    let mut pos = start + 1;
    let mut escaped = false;
    while let Some(&b) = bytes.get(pos) {
        pos += 1;
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            return Some(pos);
        }
    }
    None
}

fn skip_json_value(bytes: &[u8], start: usize) -> Option<usize> {
    let pos = skip_ascii_ws(bytes, start);
    let &first = bytes.get(pos)?;
    match first {
        b'"' => scan_json_string_end(bytes, pos),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut i = pos;
            while let Some(&b) = bytes.get(i) {
                match b {
                    b'"' => {
                        i = scan_json_string_end(bytes, i)?;
                    }
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
            None
        }
        _ => {
            let mut i = pos;
            while let Some(&b) = bytes.get(i) {
                if matches!(b, b',' | b'}' | b']') || b.is_ascii_whitespace() {
                    return Some(i);
                }
                i += 1;
            }
            None
        }
    }
}

fn has_header_name_prefix(bytes: &[u8]) -> bool {
    let trimmed = trim_ascii_whitespace(bytes);
    let Some(colon_pos) = trimmed.iter().position(|&b| b == b':') else {
        return false;
    };
    colon_pos > 0 && trimmed.get(..colon_pos).is_some_and(|name| name.iter().copied().all(is_http_token_byte))
}

fn looks_like_header_line(bytes: &[u8]) -> bool {
    let trimmed = trim_ascii_whitespace(bytes);
    let Some(colon_pos) = trimmed.iter().position(|&b| b == b':') else {
        return false;
    };
    if colon_pos == 0 {
        return false;
    }
    let Some(name) = trimmed.get(..colon_pos) else {
        return false;
    };
    if !name.iter().copied().all(is_http_token_byte) {
        return false;
    }
    name.eq_ignore_ascii_case(b"content-length") || name.eq_ignore_ascii_case(b"content-type") || bytes.ends_with(b"\r\n")
}

fn is_header_terminator(bytes: &[u8]) -> bool {
    bytes == b"\r\n" || bytes == b"\n"
}

fn is_ascii_blank(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_whitespace)
}

fn trim_ascii_whitespace(mut bytes: &[u8]) -> &[u8] {
    while let Some((&b, rest)) = bytes.split_first() {
        if b.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((&b, rest)) = bytes.split_last() {
        if b.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

const fn is_http_token_byte(b: u8) -> bool {
    matches!(
        b,
        b'0'..=b'9'
            | b'A'..=b'Z'
            | b'a'..=b'z'
            | b'!'
            | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'*'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~'
    )
}

fn build_oversized_response_fallback(id: Value, max_response_bytes: usize) -> JsonRpcResponse {
    let message = format!("response payload exceeds maximum {max_response_bytes} bytes");
    let with_id = JsonRpcResponse::err(id, ERR_INTERNAL_ERROR, message.clone(), None);
    if serialized_json_len_bounded(&with_id, max_response_bytes).is_some() {
        with_id
    } else {
        JsonRpcResponse::err(Value::Null, ERR_INTERNAL_ERROR, message, None)
    }
}

pub(super) fn write_response<W: Write>(writer: &mut W, response: &JsonRpcResponse, mode: FramingMode) -> io::Result<()> {
    write_response_with_limit(writer, response, mode, MAX_RESPONSE_BYTES)
}

pub(super) fn write_response_with_limit<W: Write>(
    writer: &mut W,
    response: &JsonRpcResponse,
    mode: FramingMode,
    max_response_bytes: usize,
) -> io::Result<()> {
    let mut buf = BoundedVecWriter::new(max_response_bytes);
    match serde_json::to_writer(&mut buf, response) {
        Ok(()) => write_frame(writer, buf.as_slice(), mode),
        Err(_) if buf.exceeded() => {
            let fallback = build_oversized_response_fallback(response.id.clone(), max_response_bytes);
            let bytes = serde_json::to_vec(&fallback).map_err(io::Error::other)?;
            write_frame(writer, &bytes, mode)
        }
        Err(err) => Err(io::Error::other(err)),
    }
}

pub(super) fn write_json_value<W: Write>(writer: &mut W, value: &Value, mode: FramingMode) -> io::Result<()> {
    write_json_value_with_limit(writer, value, mode, MAX_RESPONSE_BYTES)
}

pub(super) fn write_json_value_with_limit<W: Write>(writer: &mut W, value: &Value, mode: FramingMode, max_response_bytes: usize) -> io::Result<()> {
    let mut buf = BoundedVecWriter::new(max_response_bytes);
    match serde_json::to_writer(&mut buf, value) {
        Ok(()) => write_frame(writer, buf.as_slice(), mode),
        Err(_) if buf.exceeded() => {
            let id = value
                .as_object()
                .and_then(|obj| obj.get("id"))
                .filter(|v| matches!(v, Value::Null | Value::String(_) | Value::Number(_)))
                .cloned()
                .unwrap_or(Value::Null);
            let fallback = build_oversized_response_fallback(id, max_response_bytes);
            let bytes = serde_json::to_vec(&fallback).map_err(io::Error::other)?;
            write_frame(writer, &bytes, mode)
        }
        Err(err) => Err(io::Error::other(err)),
    }
}

pub(super) fn write_frame<W: Write>(writer: &mut W, json_bytes: &[u8], mode: FramingMode) -> io::Result<()> {
    match mode {
        FramingMode::ContentLength => {
            write!(writer, "Content-Length: {}\r\n\r\n", json_bytes.len())?;
            writer.write_all(json_bytes)?;
        }
        FramingMode::Newline => {
            writer.write_all(json_bytes)?;
            writer.write_all(b"\n")?;
        }
    }
    writer.flush()
}
