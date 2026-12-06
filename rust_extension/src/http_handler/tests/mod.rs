//! Integration tests for the HTTP handler.
//!
//! Each scenario binds a loopback listener and inspects the request the worker
//! actually sends: method, headers, body, JSON formatting and authentication.
//! `spawn_mock_server`, `read_http_request` and `read_headers` are the shared
//! arrangement, while `send_info_record` admits one record. The construction
//! path differs by scenario: most tests build through `build_http_handler`,
//! `sends_json_format` calls `FemtoHTTPHandler::with_config` directly, and the
//! authentication tests go through `HTTPHandlerBuilder` in `test_auth_header`.
//! The sibling `close`, `retry`, `drain`, `channel_property` and
//! `response_classification` submodules carry the shutdown, retry, channel and
//! classification contracts.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rstest::{fixture, rstest};
use serial_test::serial;

use crate::handler::{FemtoHandlerTrait, HandlerError};
use crate::handlers::{HTTPHandlerBuilder, HandlerBuilderTrait};
use crate::level::FemtoLevel;
use crate::log_record::FemtoLogRecord;

use self::test_support::CapturedRequest;
use super::FemtoHTTPHandler;
use super::config::{HTTPHandlerConfig, HTTPMethod, SerializationFormat};

mod test_support;

/// Spawn a mock HTTP server that captures the first request.
fn spawn_mock_server(
    listener: TcpListener,
    response_status: u16,
) -> io::Result<(SocketAddr, mpsc::Receiver<CapturedRequest>)> {
    spawn_retry_server(listener, vec![response_status])
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

/// Parses a single header line into a key-value pair.
fn parse_header_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    line.split_once(':')
        .map(|(key, value)| (key.trim().to_lowercase(), value.trim().to_owned()))
}

/// Reads all headers from the request and returns them with the content length.
fn read_headers(reader: &mut BufReader<TcpStream>) -> io::Result<(Vec<(String, String)>, usize)> {
    let mut headers = Vec::new();
    let mut content_length = 0usize;

    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line.trim().is_empty() {
            break;
        }
        let Some((key, value)) = parse_header_line(&line) else {
            continue;
        };
        if key == "content-length" {
            content_length = value.parse().unwrap_or(0);
        }
        headers.push((key, value));
    }

    Ok((headers, content_length))
}

/// Reads the request body given the content length.
fn read_body(reader: &mut BufReader<TcpStream>, content_length: usize) -> io::Result<String> {
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }
    Ok(String::from_utf8_lossy(&body).to_string())
}

/// Captures one HTTP request from a connection accepted by the mock server.
fn read_http_request(stream: &mut TcpStream) -> io::Result<CapturedRequest> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone()?);

    // Read request line
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let parts: Vec<&str> = request_line.trim().split(' ').collect();
    let method = parts.first().unwrap_or(&"").to_string();
    let path = parts.get(1).unwrap_or(&"").to_string();

    let (headers, content_length) = read_headers(&mut reader)?;
    let body = read_body(&mut reader, content_length)?;

    Ok(CapturedRequest {
        method,
        path,
        headers,
        body,
    })
}

// The fixture arranges state, so it returns Result and leaves the verdict
// to the calling test.
#[fixture]
fn tcp_listener() -> io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", 0))
}

/// Builds a handler configured to send records to the mock server.
fn build_http_handler(addr: SocketAddr) -> FemtoHTTPHandler {
    let url = format!("http://{}/log", addr);
    let config = HTTPHandlerConfig {
        url,
        method: HTTPMethod::POST,
        connect_timeout: Duration::from_secs(5),
        write_timeout: Duration::from_secs(5),
        ..Default::default()
    };
    FemtoHTTPHandler::with_config(config)
}

/// Queues one information record and propagates the handler result.
fn send_info_record(handler: &FemtoHTTPHandler, message: &str) -> Result<(), HandlerError> {
    let record = FemtoLogRecord::new("test", FemtoLevel::Info, message);
    handler.handle(record)
}

#[rstest]
fn sends_records_over_http(tcp_listener: io::Result<TcpListener>) {
    let tcp_listener = tcp_listener.expect("bind ephemeral listener");
    let (addr, rx) = spawn_mock_server(tcp_listener, 200).expect("spawn mock server");
    let handler = build_http_handler(addr);
    send_info_record(&handler, "test message").expect("record should be queued");

    let captured = rx.recv_timeout(Duration::from_secs(5)).expect("request");
    assert_eq!(captured.method, "POST");
    assert_eq!(captured.path, "/log");
    assert!(captured.body.contains("msg=test+message"));
    assert!(captured.body.contains("levelname=INFO"));

    drop(handler);
}

/// Scenario: an endpoint built through the public builder whose path holds a
/// character the HTTP client would reject.
///
/// Invariant: the built handler sends the path ureq 2 sent. The builder keeps
/// the endpoint as configured and the transport parses each request target, so
/// this drives both halves through the interface a caller actually uses. A
/// space is encoded once, and an already-encoded path is left alone.
#[rstest]
#[case::space("/log ingest", "/log%20ingest")]
#[case::already_encoded("/log%20ingest", "/log%20ingest")]
fn a_built_handler_preserves_the_endpoint_encoding(
    tcp_listener: io::Result<TcpListener>,
    #[case] path: &str,
    #[case] expected: &str,
) {
    let tcp_listener = tcp_listener.expect("bind ephemeral listener");
    let (addr, rx) = spawn_mock_server(tcp_listener, 200).expect("spawn mock server");
    let handler = HTTPHandlerBuilder::new()
        .with_url(format!("http://{addr}{path}"))
        .build_inner()
        .expect("a percent-encodable endpoint must build");
    send_info_record(&handler, "encoded path").expect("record should be queued");

    let captured = rx.recv_timeout(Duration::from_secs(5)).expect("request");
    assert_eq!(captured.path, expected);

    drop(handler);
}

#[rstest]
fn sends_json_format(tcp_listener: io::Result<TcpListener>) {
    let tcp_listener = tcp_listener.expect("bind ephemeral listener");
    let (addr, rx) = spawn_mock_server(tcp_listener, 200).expect("spawn mock server");
    let url = format!("http://{}/log", addr);
    let config = HTTPHandlerConfig {
        url,
        format: SerializationFormat::Json,
        connect_timeout: Duration::from_secs(5),
        write_timeout: Duration::from_secs(5),
        ..Default::default()
    };
    let handler = FemtoHTTPHandler::with_config(config);
    send_info_record(&handler, "json test").expect("record should be queued");

    let captured = rx.recv_timeout(Duration::from_secs(5)).expect("request");
    let content_type = captured
        .headers
        .iter()
        .find(|(k, _)| k == "content-type")
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    assert_eq!(content_type, "application/json");
    assert!(captured.body.contains("\"msg\":\"json test\""));

    drop(handler);
}

/// Helper function for testing authentication headers.
///
/// # Parameters
/// - `listener`: The TCP listener to use for the mock server
/// - `configure_auth`: Closure to configure authentication on the builder
/// - `verify_header`: Closure to verify the authorization header value
/// - `message`: The test message to send
fn test_auth_header<F, V>(
    listener: TcpListener,
    configure_auth: F,
    verify_header: V,
    message: &str,
) -> Result<(), Box<dyn std::error::Error>>
where
    F: FnOnce(HTTPHandlerBuilder) -> HTTPHandlerBuilder,
    V: FnOnce(&str),
{
    let (addr, rx) = spawn_mock_server(listener, 200)?;
    let url = format!("http://{}/log", addr);
    let builder = HTTPHandlerBuilder::new().with_url(url);
    let handler = configure_auth(builder).build_inner()?;
    send_info_record(&handler, message)?;

    let captured = rx.recv_timeout(Duration::from_secs(5))?;
    let auth = captured
        .headers
        .iter()
        .find(|(k, _)| k == "authorization")
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    verify_header(auth);

    drop(handler);
    Ok(())
}

#[rstest]
fn sends_basic_auth_header(tcp_listener: io::Result<TcpListener>) {
    let tcp_listener = tcp_listener.expect("bind ephemeral listener");
    test_auth_header(
        tcp_listener,
        |builder| builder.with_basic_auth("user", "pass"),
        |auth| {
            assert!(auth.starts_with("Basic "));
            // "user:pass" base64 encoded is "dXNlcjpwYXNz"
            assert!(auth.contains("dXNlcjpwYXNz"));
        },
        "auth test",
    )
    .expect("auth header test must complete");
}

#[rstest]
fn sends_bearer_token(tcp_listener: io::Result<TcpListener>) {
    let tcp_listener = tcp_listener.expect("bind ephemeral listener");
    test_auth_header(
        tcp_listener,
        |builder| builder.with_bearer_token("my-secret-token"),
        |auth| {
            assert_eq!(auth, "Bearer my-secret-token");
        },
        "bearer test",
    )
    .expect("bearer token test must complete");
}

/// Stays serial because the refused record after the close warns through the
/// process-wide `log` sink, which the serial `drop_reporting` tests read and
/// count; an overlapping warning would join their tally.
#[rstest]
#[serial]
fn handler_closes_gracefully(tcp_listener: io::Result<TcpListener>) {
    let tcp_listener = tcp_listener.expect("bind ephemeral listener");
    let (addr, rx) = spawn_mock_server(tcp_listener, 200).expect("spawn mock server");
    let mut handler = build_http_handler(addr);
    send_info_record(&handler, "close test").expect("record should be queued");
    handler.close();
    assert!(
        !handler.flush(),
        "closed handler should reject further flushes"
    );
    let error = send_info_record(&handler, "after close")
        .expect_err("closed handler should reject new records");
    assert_eq!(error, HandlerError::Closed);
    let captured = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("close should let the worker process the queued request");
    assert!(
        captured.body.contains("msg=close+test"),
        "close should let the worker deliver the queued record"
    );
}

/// Spawn a mock HTTP server that returns different status codes on successive requests.
///
/// The server handles requests sequentially, returning the status codes from the
/// provided slice in order. Once all statuses are exhausted, the server stops.
fn spawn_retry_server(
    listener: TcpListener,
    statuses: Vec<u16>,
) -> io::Result<(SocketAddr, mpsc::Receiver<CapturedRequest>)> {
    let addr = listener.local_addr()?;
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        for status in statuses {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            // A malformed request means the test will time out on recv,
            // which fails the test without panicking in this thread.
            let Ok(captured) = read_http_request(&mut stream) else {
                break;
            };
            let response = format!(
                "HTTP/1.1 {} {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                status,
                status_text(status)
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = tx.send(captured);
        }
    });

    Ok((addr, rx))
}

#[path = "../close_tests.rs"]
mod close;

// What the handler reports when it drops records, including the drops it
// refuses after close.
#[path = "../drop_reporting_tests.rs"]
mod drop_reporting;

// The rendered text at and below the saturation boundary.
#[path = "../saturated_reporting_tests.rs"]
mod saturated_reporting;

// The worker-side count a normal flush must report, kept apart from
// `drop_reporting` so both files stay clear of the size limit.
#[path = "../worker_flush_reporting_tests.rs"]
mod worker_flush_reporting;

#[path = "../retry_tests.rs"]
mod retry;
// Contracts for what the worker does with the shutdown signal, as opposed to
// what the handler does with the acknowledgement.
#[path = "../drain_tests.rs"]
mod drain;

// Properties of the command queue that decide whether an unread shutdown
// acknowledgement disconnects or leaves `close` waiting out its budget.
#[path = "../channel_property_tests.rs"]
mod channel_property;
// Response classification tests (unit tests for the worker module)
#[path = "../response_classification_tests.rs"]
mod response_classification;
// Contracts for the bytes one request puts on the wire.
#[path = "../request_shape_tests.rs"]
mod request_shape;

// Transport-origin admission tests: marked records never enter the queue.
#[path = "../origin_tests.rs"]
mod origin;
