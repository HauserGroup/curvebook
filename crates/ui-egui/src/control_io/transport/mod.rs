//! Loopback TCP listener, bounded JSON-lines framing, HTTP rejection, and auth handshake.

mod auth_protocol;
mod client_pool;
mod limits;
mod line_reader;
mod server;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use auth_protocol::serialize_response;
pub use auth_protocol::{handle_control_line, handle_control_line_with_action, parse_control_request};
pub use client_pool::{ControlAdmissionError, ControlClientPool, ControlClientSlotGuard};
pub use limits::{
    CONTROL_AUTH_FAILURE_DELAY, CONTROL_CLIENT_IDLE_TIMEOUT, CONTROL_HTTP_FORBIDDEN_RESPONSE, CONTROL_LINE_READ_DEADLINE, CONTROL_PRE_AUTH_LIFETIME,
    CONTROL_REQUEST_QUEUE_CAPACITY, LoopbackListener, LoopbackStream, MAX_AUTHENTICATED_CONTROL_CLIENTS, MAX_CONTROL_LINE_BYTES,
    MAX_LIVE_PRE_AUTH_CONTROL_THREADS, MAX_PRE_AUTH_CONTROL_CLIENTS, MAX_PRE_AUTH_CONTROL_LINE_BYTES, MAX_PRE_AUTH_EMPTY_LINES,
    MAX_PRE_AUTH_FAILURES, bind_control_tcp_listener, build_control_stream_evict_hook, is_http_request_line, parse_control_port,
    validate_loopback_addr,
};
pub use line_reader::{
    ControlLineReadStatus, drain_oversized_control_reader_briefly, read_bounded_control_line_with_deadlines, read_bounded_control_line_with_eviction,
    read_bounded_control_line_with_shutdown,
};
pub use server::{
    recv_control_reply_bounded, run_control_tcp_server, serve_control_listener, serve_control_listener_with_hook, serve_control_stream,
    serve_control_stream_with_quit, serve_control_stream_with_quit_and_hook, serve_control_stream_with_quit_and_token,
};
#[cfg(test)]
pub(super) use server::{serve_control_listener_with_handler, serve_control_stream_with_handler};
