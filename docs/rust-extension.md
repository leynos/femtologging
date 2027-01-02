# Rust Extension

This project includes a small Rust extension built with
[PyO3](https://pyo3.rs/) (currently pinned to `0.30.1`). Initially, it exposed
only a trivial `hello()` function and the `FemtoLogger` class. It has since
grown to provide the core handler implementations as well:

- `FemtoStreamHandler` writes log records to `stdout` or `stderr` on a
  background thread.
- `FemtoFileHandler` persists records to a file, also using a dedicated worker
  thread. It now provides `flush()` and `close()` to deterministically manage
  that thread.

The file handler lives under `rust_extension/src/handlers/file`. ADR 0004's
batching work prompted a split into focused submodules, so the public handler
API could stay stable while the implementation remained readable. The list
below covers the primary runtime and test-support modules declared from
`rust_extension/src/handlers/file/mod.rs`; it is a guide to the current module
shape rather than a promise that every future internal helper will appear here:

1. `mod.rs` — the public `FemtoFileHandler` entry point that wires the module
   tree together and re-exports the file-handler surface.
2. `config.rs` — configuration types shared with the Python bindings and the
   higher-level builders.
3. `builder_options.rs` — worker construction options such as rotation
   strategy injection and test-only start barriers.
4. `handler_impl.rs` — the `FemtoHandlerTrait` and `Drop` implementations that
   define the handler's runtime semantics.
5. `io_utils.rs` — writer-side helpers for opening files and emitting
   formatted records.
6. `validations.rs` — constructor and Python-binding guards for capacity and
   flush-interval validation.
7. `worker.rs` — the asynchronous consumer thread, including ADR 0004's batch
   draining, flush tracking, and worker lifecycle management.
8. `policy.rs` — parsing for file-handler overflow policy strings such as
   `"drop"`, `"block"`, and `"timeout:N"`.
9. `test_support.rs` — shared Rust-test logging capture helpers used by the
   file-handler test modules behind `#[cfg(test)]`.

This split keeps the ADR 0004 batching changes local to `worker.rs` and its
helpers instead of forcing `mod.rs` to carry validation, I/O, builder, and
runtime concerns in one file.

ADR 0004's file-handler work also changed the worker contract in two ways that
matter for contributors working below the Python API surface:

- `BatchConfig` now owns the worker's drain-loop capacity. Construction is
  fallible, so `BatchConfig::new(...)` rejects zero and
  `HandlerConfig -> WorkerConfig` conversion wires a validated batch size into
  `worker.rs` before the thread starts.
- Flushes now use per-call acknowledgement channels instead of a handler-wide
  receiver. `FileCommand::Flush` carries a fresh `Sender<io::Result<()>>`, and
  `FemtoFileHandler::flush()` only reports success when that specific worker
  flush sends `Ok(())` back before the deadline.

Inside `worker.rs`, batching follows ADR 0004's "block once, then drain"
strategy. `recv_batch()` blocks for the first command, then uses `try_recv()`
to pull additional pending commands up to `BatchConfig.capacity()` with no
extra delay under light traffic. `WorkerState::process_batch()` applies each
drained `FileCommand` in order, so queued records and explicit flush requests
still preserve deterministic shutdown and acknowledgement semantics.

The logger follows the same file-size discipline. `rust_extension/src/logger`
now splits responsibilities between:

1. `mod.rs` — the public `FemtoLogger` surface, shared state, and PyO3 methods.
2. `producer/mod.rs` — producer-path level checks, filter evaluation, handler
   snapshotting, and dispatch. The logging entry points (`log`,
   `log_with_metadata`) live in `producer/entry.rs`, the invalid-context
   diagnostic in `producer/drop_diagnostic.rs`, admission classification in
   `producer/admission.rs`, the handler-filter chain in
   `producer/handler_filters.rs`, and `producer/boundary.rs` materializes
   Python message calls after the level gate, applies the message-format-error
   and truncation counters, and hands owned text to `log_record_with_capture`.
3. `worker.rs` — the logger's construction path: it resolves the shared pool
   and stores the shard the logger was assigned.
4. `dispatcher/mod.rs` — the process-wide pool of dispatch shards, its fallible
   startup, round-robin shard assignment, and the bound on how many shards a
   machine may have.
5. `dispatcher/shard/` — one shard: its bounded job queue and drain barrier
   (`mod.rs`), the shard-wide permits and the per-logger in-flight budget
   (`budget.rs`), and the worker loop that runs each handler under
   `catch_unwind` (`worker.rs`). The drain barrier is what `Drop` and `flush()`
   wait on.
6. `dispatcher/shards.rs` — the pool's started shards. The first is stored
   apart from the rest, so a pool of zero shards cannot be built and a slot
   lookup past the end falls back to that first shard. Compiled only when
   `loom` is not set, together with `dispatcher/shards_tests.rs` and
   `dispatcher/shards_property_tests.rs`: `dispatcher/mod.rs` declares
   `mod shards` under `#[cfg(not(loom))]`, because a Loom model owns its own
   single shard and has no pool to hold a list of them. Including the module
   there would leave it with no caller, and the Loom Clippy lane denies
   warnings.
7. `message_interpolation/` — the bounded Python message boundary: template and
   output byte accounting, Python interpolation operations, caller-thread
   guards, and the materializer that hands owned text to the producer. See
   [the developer guide](developers-guide.md#bounded-python-message-interpolation)
   for the contract and its evidence.

The split matters beyond file size: shard cardinality is now a property of the
machine rather than of the logger count, so `dispatcher/mod.rs` is where the
thread-per-logger amplification recorded in ADR 0007 was removed. Producer and
worker contracts also stay testable in isolation, since a test can be handed a
pool of its own instead of the process-wide one.

## Builder composition

The handler builders reuse a small shared state machine so both the Rust and
Python APIs surface identical fluent setters. The diagram below illustrates how
`CommonBuilder` embeds into each handler-specific builder, and how
`FileLikeBuilderState` composes the shared configuration required by file-based
handlers.

```mermaid
classDiagram
    class CommonBuilder {
        +set_capacity(capacity: usize)
        capacity: Option<NonZeroUsize>
        capacity_set: bool
    }
    class FileLikeBuilderState {
        +set_capacity(capacity: usize)
        common: CommonBuilder
    }
    class FileHandlerBuilder {
        state: FileLikeBuilderState
    }
    class StreamHandlerBuilder {
        common: CommonBuilder
    }
    class RotatingFileHandlerBuilder {
        state: FileLikeBuilderState
    }
    FileLikeBuilderState *-- CommonBuilder : composition
    FileHandlerBuilder *-- FileLikeBuilderState : composition
    RotatingFileHandlerBuilder *-- FileLikeBuilderState : composition
    StreamHandlerBuilder *-- CommonBuilder : composition
```

```rust
use femtologging_rs::handlers::file::{FemtoFileHandler, HandlerConfig};
```

The module initializer `_femtologging_rs` delegates registration of
Python-specific builders and errors to
[`add_python_bindings`](./add-python-bindings.md). This helper keeps
conditional compilation concise by grouping Python-only items in one place. The
crate re-exports these builder types, and `FilterBuildErrorPy` when the
`python` feature is enabled, so they remain available from the public API.

## Public API Re-exports

The crate exposes selected types from its internal modules so consumers can
configure loggers without digging into submodules. These items are always
available, though they are added to the Python module only when the `python`
feature is enabled via [`add_python_bindings`](./add-python-bindings.md).

Public API re-exports.

| Symbol                        | Source module                                           |
| ----------------------------- | ------------------------------------------------------- |
| `ConfigBuilder`               | `config::ConfigBuilder`                                 |
| `FormatterBuilder`            | `config::FormatterBuilder`                              |
| `LoggerConfigBuilder`         | `config::LoggerConfigBuilder`                           |
| `FemtoFilter`                 | `filters::FemtoFilter`                                  |
| `FilterBuildError`            | `filters::FilterBuildError`                             |
| `FilterBuildErrorPy`          | `filters::FilterBuildErrorPy` (python feature)          |
| `FilterBuilderTrait`          | `filters::FilterBuilderTrait`                           |
| `LevelFilterBuilder`          | `filters::LevelFilterBuilder`                           |
| `NameFilterBuilder`           | `filters::NameFilterBuilder`                            |
| `PythonCallbackFilterBuilder` | `filters::PythonCallbackFilterBuilder` (python feature) |
| `DefaultFormatter`            | `formatter::DefaultFormatter`                           |
| `FemtoFormatter`              | `formatter::FemtoFormatter`                             |
| `FemtoHandler`                | `handler::FemtoHandler`                                 |
| `FemtoHandlerTrait`           | `handler::FemtoHandlerTrait`                            |
| `FileHandlerBuilder`          | `handlers::FileHandlerBuilder`                          |
| `HandlerBuilderTrait`         | `handlers::HandlerBuilderTrait`                         |
| `HandlerConfigError`          | `handlers::HandlerConfigError`                          |
| `HandlerIOError`              | `handlers::HandlerIOError`                              |
| `StreamHandlerBuilder`        | `handlers::StreamHandlerBuilder`                        |
| `FemtoLevel`                  | `level::FemtoLevel`                                     |
| `FemtoLogRecord`              | `log_record::FemtoLogRecord`                            |
| `RecordMetadata`              | `log_record::RecordMetadata`                            |
| `FemtoLogger`                 | `logger::FemtoLogger`                                   |
| `QueuedRecord`                | `logger::QueuedRecord`                                  |
| `FemtoStreamHandler`          | `stream_handler::FemtoStreamHandler`                    |
| `StreamHandlerConfig`         | `stream_handler::HandlerConfig`                         |

Packaging is handled by [maturin](https://maturin.rs/). Development and CI use
the maturin pinned in the development group of `pyproject.toml`, while the
build-system requirement there is a bounded range. The `[tool.maturin]` section
declares the extension module as `femtologging._femtologging_rs`, so running
`pip install .` automatically builds the Rust code. Windows users may need the
MSVC build tools installed, or may need to run maturin with
`--compatibility windows` to build.

PyO3 0.25 introduced `Bound` return types for constructors such as
`PyDict::new(py)`. When dictionaries must be returned to Python, use
`pyo3::IntoPyObjectExt::into_py_any(d, py)` rather than the pre‑0.25 pattern of
`unbind().into()`. This keeps the object bound to the Global Interpreter Lock
(GIL) during conversion.

```rust
let d = pyo3::types::PyDict::new(py);
let obj = pyo3::IntoPyObjectExt::into_py_any(d, py)?;
```

`FemtoLogRecord` now groups its contextual fields into a `RecordMetadata`
struct. Each record stores a timestamp, source file and line, module path and
thread ID. The thread name is included when available, along with any
structured key‑value pairs. Use `FemtoLogRecord::new` for default metadata or
`FemtoLogRecord::with_metadata` to supply explicit values.

`FemtoLevel` defines the standard logging levels (`TRACE`, `DEBUG`, `INFO`,
`WARN`, `ERROR`, `CRITICAL`). Each `FemtoLogger` holds a current level and
drops messages below that threshold. The `set_level()` method updates the
logger's minimum level using a `FemtoLevel` value. Likewise, `log()` accepts a
`FemtoLevel` and message, returning the formatted string or `None` when a
record is filtered out.

### Feature-gated test seams

`TestConfig` and `FemtoFileHandler::with_writer_for_test()` exist only for unit
tests and builds that enable the non-default `test-util` feature. The
`FemtoRotatingFileHandler` equivalent and the crate-root re-exports follow the
same gate, so a default-feature consumer cannot name them. `test-util` is never
part of a package build; see
[Maturin build features](developers-guide.md#maturin-build-features) for the
production and test commands.

### Log record structure

`FemtoLogRecord` stores a single `FemtoLevel` value as its source of truth for
the log level. The `level_str()` method provides zero-allocation access to the
canonical string representation via `FemtoLevel::as_str()`. This design
eliminates split-brain scenarios where string and enum representations could
diverge.

```mermaid
classDiagram
    class FemtoLevel {
        <<enum>>
        Trace
        Debug
        Info
        Warn
        Error
        Critical
        +as_str() &'static str
    }

    class RecordMetadata {
        +String module_path
        +String filename
        +u32 line_number
        +String thread_name
    }

    class ExceptionPayload
    class StackPayload

    class FemtoLogRecord {
        +String logger
        +FemtoLevel level
        +String message
        +RecordMetadata metadata
        +Option~ExceptionPayload~ exception_payload
        +Option~StackPayload~ stack_payload
        +new(logger: &str, level: FemtoLevel, message: &str) FemtoLogRecord
        +level_str() &'static str
        +with_exception(payload: ExceptionPayload) FemtoLogRecord
        +with_stack(payload: StackPayload) FemtoLogRecord
    }

    FemtoLogRecord --> FemtoLevel : has
    FemtoLogRecord --> RecordMetadata : has
    FemtoLogRecord --> ExceptionPayload : optional
    FemtoLogRecord --> StackPayload : optional
```

*Figure 1: Core record structure. `FemtoLogRecord` stores a single `FemtoLevel`
value as its source of truth. The `level_str()` method provides zero-allocation
access to the canonical string representation via `FemtoLevel::as_str()`.*

```mermaid
classDiagram
    class FemtoLogRecord {
        +level_str() &'static str
    }

    class LevelFilter {
        +Option~FemtoLevel~ min_level
        +Option~FemtoLevel~ max_level
        +should_log(record: &FemtoLogRecord) bool
    }

    class FemtoLogger {
        +AtomicU8 level
        +log_record(record: FemtoLogRecord) Option~String~
        +is_enabled_for(level: FemtoLevel) bool
    }

    class DefaultFormatter {
        +format(record: &FemtoLogRecord) String
    }

    class PythonFormatter {
        +record_to_dict(py: Python, record: &FemtoLogRecord) PyObject
    }

    class PyHandler {
        +handle_record(py: Python, record: &FemtoLogRecord)
    }

    class SerializableRecord {
        +&str level
        +From<&FemtoLogRecord>
    }

    LevelFilter --> FemtoLogRecord : reads level()
    FemtoLogger --> FemtoLogRecord : owns
    FemtoLogger --> LevelFilter : uses

    DefaultFormatter --> FemtoLogRecord : reads level_str()
    PythonFormatter --> FemtoLogRecord : reads level() and level_str()
    PyHandler --> FemtoLogRecord : passes level_str()

    SerializableRecord --> FemtoLogRecord : borrows level_str()
```

*Figure 2: Consumer relationships. Components read the log level through
`level()` for comparisons or `level_str()` for string output. All string access
is zero-allocation via `FemtoLevel::as_str()`.*

## Producer-thread filter flow

The filter trait now returns structured decisions instead of a bare `bool`.
This keeps Rust-native filters cheap while giving Python callback filters a
place to return enrichment captured from a mutable `logging.LogRecord` view.

```text
FemtoLogger::log_record(record)
    -> apply_filters(&mut record)
        -> filter.decision(record, &mut FilterContext)
            -> FilterDecision { accepted, enrichment }
        -> record.metadata_mut().key_values.extend(enrichment)
    -> dispatch_to_handlers(record)
```

`FilterDecision` lives in `filters/mod.rs` and carries:

- `accepted`: whether the record continues through the pipeline.
- `enrichment`: Rust-owned key/value pairs copied onto the record before it
  crosses the queue boundary.

`FilterContext` is per-record scratch state shared across filters during one
producer-path evaluation. The Python implementation uses it to cache a single
mutable `LogRecord` view so multiple callback filters can inspect and enrich
the same record without recreating Python objects for each filter.

In practice the contract looks like this:

```rust
use std::collections::BTreeMap;

use femtologging_rs::filters::{FemtoFilter, FilterContext, FilterDecision};
use femtologging_rs::log_record::FemtoLogRecord;

struct AllowAllFilter;

impl FemtoFilter for AllowAllFilter {
    fn decision(
        &self,
        _record: &mut FemtoLogRecord,
        _context: &mut FilterContext,
    ) -> FilterDecision {
        FilterDecision {
            accepted: true,
            enrichment: BTreeMap::from([("request_id".to_string(), "req-123".to_string())]),
        }
    }
}
```

### Enrichment validation

Python callback enrichment is validated in
`rust_extension/src/filters/python_callback_validation.rs` before it is copied
into `RecordMetadata.key_values`.

- Keys must be non-empty strings and must not collide with stdlib
  `logging.LogRecord` fields or femtologging-reserved metadata names.
- Values are limited to `str`, `int`, `float`, `bool`, and `None`; scalar
  values are stringified into Rust-owned metadata.
- Bounds are enforced at 64 keys per record, 64 UTF-8 bytes per key,
  1,024 UTF-8 bytes per value, and 16 kibibytes (KiB) total serialized
  enrichment per record.

Rejected enrichment raises a Python exception inside the callback path; the
logger catches that failure, emits a warning, and drops the record rather than
letting Python objects cross into worker threads.

## Python configuration bridge

The Python `dictConfig` parity layer is split into two focused helpers:

- `femtologging/_config_filters.py` validates top-level filter entries and
  builds `LevelFilterBuilder`, `NameFilterBuilder`, or
  `PythonCallbackFilterBuilder` instances from declarative and factory forms.
- `femtologging/_filter_factory.py` resolves stdlib-style dotted paths used by
  `{"()": ...}` filter entries, following the same module/attribute traversal
  rules as `logging.config.dictConfig`.

This keeps the Rust extension focused on runtime behaviour, while Python
retains responsibility for importing arbitrary user-defined factories. Factory
entries are trusted-code-equivalent: a dotted target imports modules during
resolution and is then invoked, while a direct callable object is invoked
without resolution. `dictConfig(config, allow_factories=False)` rejects any
top-level filter entry containing `"()"` before this bridge is reached. See the
[filter factory trust boundary](users-guide.md#filter-factories-run-code).

## HTTP handler builder bindings

`HTTPHandlerBuilder` exposes a compatibility-preserving Python surface from
`rust_extension/src/handlers/http_builder/python_bindings.rs`.

- `with_endpoint(url, method=None)` is the preferred combined setter for the
  request URL and HTTP method.
- `with_auth(config)` accepts either `{"token": "..."}` or
  `{"username": "...", "password": "..."}` and validates mixed or incomplete
  payloads eagerly.
- Legacy `with_url`, `with_method`, `with_basic_auth`, and
  `with_bearer_token` methods remain available so existing code keeps working,
  but the typed stub surface points users at the combined methods first.

## HTTP transport and TLS

The native HTTP worker uses ureq 3.4 with its default `rustls` and `gzip`
features. The migration from ureq 2 keeps the transport's observable behaviour;
the contracts below are pinned by
`rust_extension/src/http_handler/request_shape_tests.rs` (with
`request_shape_tests/redirects.rs`, `request_shape_tests/redirect_responses.rs`
and `request_shape_tests/endpoint.rs`), `redirect_tests.rs`, and `tls_tests.rs`.

- **TLS trust.** The agent selects `TlsProvider::Rustls` with
  `RootCerts::WebPki`, so certificates are validated against the WebPKI roots
  compiled into the binary. That is what ureq 2 actually did: enabling its
  `native-tls` feature only made a native-tls connector available for an
  `AgentBuilder` to select, and the handler never selected one, so the default
  Rustls connector with `webpki_roots` validated every request. Naming the
  provider and the roots keeps that policy explicit instead of inheriting it
  from whatever the current ureq default happens to be.
- **Timeouts.** `connect_timeout` maps to `timeout_connect`, which ureq 3
  applies to connection establishment including the TLS handshake.
  `write_timeout` maps to `timeout_global`, which bounds the whole attempt:
  request, response headers, and any body read. ureq 3 checks the global
  timeout during every phase, so it bounds connection establishment too: a
  connect may run for at most `min(connect_timeout, write_timeout)`, while the
  attempt as a whole still ends at `write_timeout`. ureq 2 exempted its connect
  phase from the overall deadline, so a configuration whose connect timeout is
  larger than its write timeout now fails sooner. The verdict is unchanged - a
  connection that outlived the attempt budget could never deliver the record,
  and both versions report a transport error - and only the time to failure
  differs. The redirect chain is part of the same attempt: the transport gives
  each hop only the time left in the budget, so a chain cannot restart it, and
  the pooled agent is reused across hops. A shutdown drain rebuilds the agent
  around the remaining budget as its global timeout and hands that same budget
  to the chain, so no attempt can outlive the deadline the handler waits on.
- **Status handling.** `http_status_as_error(false)` leaves every response with
  a status to the retry classifier: 2xx succeeds, 429 and 5xx retry, and other
  4xx responses are permanent. A `StatusCode` error is classified the same way
  if that setting is ever changed.
- **Proxy discovery.** `proxy(None)` keeps ureq 3's `Proxy::try_from_env`
  default switched off, matching ureq 2 without its `proxy-from-env` feature.
- **Endpoint handling.** `HTTPHandlerBuilder` validates the configured URL with
  `url::Url`, the parser ureq 2 used for every request, and rejects a scheme
  other than `http` or `https`, or an endpoint `http::Uri` cannot express. The
  endpoint itself is stored as configured; the transport parses each request
  target with `url::Url` at send time, which is when ureq 2 parsed it. A space
  or other character that must be percent-encoded is therefore encoded once, on
  the way to the wire: `http://host/log ingest` still reaches the collector as
  `/log%20ingest`. ureq 3 parses the string as an `http::Uri` and rejects a raw
  space, so parsing here keeps the accepted endpoints and the bytes sent
  unchanged. An endpoint that cannot be parsed is rejected when the handler is
  built rather than failing on every attempt.
- **Redirects.** The transport follows the chain itself
  (`http_handler/redirect.rs`) with ureq 2's rules, and gives the agent
  `max_redirects(0)` with `max_redirects_will_error(false)` so that ureq
  returns every 3xx response instead of following it. The
  `RedirectAuthHeaders::Never` setting stays as the statement of the same
  credential policy, not as the mechanism. ureq 2 followed at most four
  redirects and then reported the fifth redirect response as a transport error;
  the original request plus four redirects is the boundary kept here.
  - A 301, 302 or 303 is re-requested as a GET, and a 307 or 308 only for a GET.
    Anything else - a 300, 304 or 305, or a 307 or 308 answering a POST whose
    body cannot be replayed - is returned to the classifier, which makes it
    permanent. ureq 3 would follow the 300 and then record the collector's
    `200` as a delivered record.
  - A redirect with no `Location`, or one whose `Location` is not valid UTF-8,
    is returned to the classifier as well; ureq 2 read both as a missing header.
  - The `Location` is resolved with `url::Url::join`, as ureq 2 did, so a
    relative target works and a value such as `/log ingest` is followed to
    `/log%20ingest`. ureq 3 would refuse the unencoded space.
  - `Authorization` and `Cookie` are removed before the target is requested, and
    no body is sent, matching ureq 2. A custom credential header such as
    `X-Api-Key` is forwarded, as it was under ureq 2.
- **Headers.** Authentication, configured headers, and the POST content type
  are resolved into one case-insensitive map before the request is built,
  because ureq 3 appends a header per call instead of replacing it. Configured
  authentication is applied first, a custom header of the same name replaces
  it, and the serialization format's content type replaces a custom
  `Content-Type` on a POST. A GET request appends its payload to the existing
  query with `&`, or starts one with `?`. Because ureq 3 validates what ureq 2
  wrote to the wire verbatim, a handler built through `HTTPHandlerBuilder`
  rejects a header name, header value, or credential it cannot encode. The
  build fails with an invalid-configuration error, and the message never
  includes a header value.
- **Response bodies.** The worker classifies the status and never reads a
  response body, redirect or final, so a body that is declared and never
  arrives cannot delay an attempt or turn a verdict into a retry.
- **No internal retries.** ureq 2 retried an idempotent request once when a
  recycled connection had closed. ureq 3 does not, so a GET that hits a stale
  pooled connection surfaces as a transport error and is retried by the
  handler's own backoff policy.

## HTTP handler shutdown contract

`FemtoHTTPHandler::close` in `rust_extension/src/http_handler/handler.rs` is
bounded by `flush_timeout`, which the handler takes from `write_timeout`.
`Drop` calls `close`, so the same bound applies to a handler that is simply
dropped.

Pending handler-side drops are reported through the process-wide `log` adapter
before the bounded shutdown wait begins. That report is not covered by
`flush_timeout`: the adapter's sink belongs to the embedding process, so a sink
that blocks delays `close()` past the budget rather than costing the count. The
same applies when the handler is dropped without an explicit `close()`, because
`Drop` runs the same close path.

`request_shutdown` returns a `ShutdownOutcome` rather than discarding the
result, and one deadline, computed once from `flush_timeout`, covers both of
its steps: queueing `HTTPCommand::Shutdown` on the bounded command channel with
`send_deadline`, and waiting for the acknowledgement with `recv_deadline`. The
send is inside the budget because a full channel blocks it until the worker
next reads a command, which a worker stuck mid-request does not do.

- `ShutdownOutcome::Finished` covers an acknowledgement, a disconnected
  command channel, and a dropped acknowledgement channel. Each means the worker
  has left its loop or is leaving it, so `close` joins it. The join is kept
  because it is what reports a worker panic.
- `ShutdownOutcome::TimedOut` covers a send or a receive that ran out of
  budget. `abandon_worker` logs a warning naming the budget and takes the join
  handle, so neither `close` nor a later `Drop` waits on it. It also aborts the
  signal first: the detached thread is the only other holder, so a signal left
  in `Draining` would keep telling it that budget remained past the deadline it
  had already reached. The detached worker finishes only the request already in
  flight, and then discards everything still queued instead of sending it: an
  aborted signal makes `clamp` return `None`, so no further connect or write
  begins. It exits on its own with nothing left to join it.

This is the contract `FemtoStreamHandler::close` already follows: acknowledge
or be abandoned, with the timeout warned about rather than swallowed.
`rust_extension/src/http_handler/close_tests.rs` covers the two branches and
the full-channel send.

## Runtime level updates

`FemtoLogger` supports dynamic log level changes at runtime via `set_level()`
and a `level` property getter. These operations are thread-safe:

- **Storage:** The level is stored in an `AtomicU8`, enabling lock-free reads
  and writes across producer and consumer threads.
- **Memory ordering:** Both getter and setter use `Ordering::Relaxed`. This
  provides atomicity without synchronization overhead, appropriate because
  level changes do not need to synchronize with other memory operations.
- **Behaviour:** Level changes take effect immediately for subsequent `log()`
  calls. Records already in the handler queue are not affected.

### Python API

```python
from femtologging import FemtoLogger

logger = FemtoLogger("app")
logger.set_level("ERROR")  # Only ERROR and above will be logged
print(logger.level)  # "ERROR"
logger.set_level("DEBUG")  # Now DEBUG and above
```

### Rust API

```rust
use femtologging_rs::{FemtoLogger, FemtoLevel};

let logger = FemtoLogger::new("app".into());
logger.set_level(FemtoLevel::Error);
assert_eq!(logger.get_level(), FemtoLevel::Error);
```

## Rust log crate bridge

When built with the default `log-compat` feature, femtologging can act as the
backend for Rust's `log` facade. Call `femtologging.setup_rust_logging()` early
during application start-up to install a global Rust logger that forwards
`log::info!()` and similar calls into femtologging handlers.

This installs a global logger for the entire Rust process. If another global
logger is already installed, `setup_rust_logging()` raises `RuntimeError` and
does not replace it. The call is idempotent after a successful install.

Warnings from femtologging's own Rust targets are written to stderr when this
bridge is installed. They are kept out of the handler pipeline to prevent a
warning from recursively entering the logger that emitted it.

The bridge also records whether a record was produced by HTTP transport work.
An HTTP handler marks its worker thread for the whole delivery lifetime, which
covers `ureq`'s DEBUG records under `ureq.run`, `ureq.pool`, and
`ureq.unversioned.resolver`. A marked record reaches non-HTTP handlers but
every HTTP handler silently ignores it after its closed-handler check, so a
delivery cannot manufacture the next request. The marker is captured at bridge
entry and suspended for the rest of the call, so a filter, formatter, or
handler that logs during dispatch produces an ordinary application record. Only
bridge records created on a marked worker thread are marked. Records rebuilt in
Python and records passed directly to `FemtoHTTPHandler.handle` are not.

The bridge's `enabled()` check applies the target logger's current level
threshold. The `log` crate reaches it only after the process-wide maximum has
admitted the level and the macro's arguments have been evaluated, so an
expensive argument for a target held below that maximum still runs; add a
`log::log_enabled!` guard for the target when that matters. Rust targets using
`module::path` are normalized to femtologging's dotted `module.path` names. A
registered target uses its own live logger level; an unknown valid target uses
the default new-logger level (`INFO`) while the registry can still admit it,
and the root logger's level once it cannot, because dispatch then falls back to
root. An invalid target falls back to the root logger's level when a root
logger is registered, or to `INFO` otherwise. Target levels are not inherited
from parent loggers.

This check considers logger levels only: it does not inspect filters or
handlers, so `enabled()` returning `true` means the target level accepts the
record, not that a handler will deliver it. The prefilter does not attach to
Python, create a logger, or emit a log message. The process-wide
`log::max_level()` is a conservative macro prefilter, recomputed when logger
levels or the registry change. Its threshold is derived from all registered
logger levels plus the default level for unknown targets, so it does not
suppress a record the bridge would dispatch.

Users building the extension from source may disable the bridge with
`cargo build --no-default-features`, or re-enable it explicitly with
`--features log-compat`.

## Rust tracing bridge

When built with the default `tracing-compat` feature, femtologging also ships
`femtologging_rs::tracing_compat::layer()` and the `FemtoTracingLayer` type for
use with `tracing_subscriber`.

```rust
use femtologging_rs::tracing_compat::layer;
use tracing_subscriber::prelude::*;

let subscriber = tracing_subscriber::registry().with(layer());
tracing::subscriber::with_default(subscriber, || {
    tracing::info!(target: "app::worker", request_id = "req-42", "hello");
});
```

The layer converts tracing events into `FemtoLogRecord`s and dispatches them
through the normal femtologging handler queues. It mirrors the `log` bridge's
target routing rules by normalizing `::` to `.`, falling back to the root
logger for invalid targets, and preserving logger-level filtering through
`FemtoLogger`.

Structured tracing fields are stored in `record.metadata.key_values`. Active
span context is merged into the same map using deterministic keys such as
`span.0.name`, `span.0.request_id`, and `span.1.attempt`, ordered from the
outermost active span inward. Targets in the `femtologging` namespace are
ignored to prevent recursive feedback loops from the library's own internal
diagnostics. Field capture is bounded before dispatch; the limits and their
truncation policy are listed in
[Tracing capture limits](users-guide.md#tracing-capture-limits).

The layer applies the same transport-origin rule as the `log` bridge. A tracing
event emitted on an HTTP worker thread while it delivers a record is marked, so
HTTP handlers ignore it after their closed-handler check while non-HTTP
handlers still receive it. The marker is captured before field capture and
suspended for the rest of `on_event`, so user code reached during dispatch does
not inherit it.

For Python-first start-up flows, `femtologging.setup_rust_tracing()` installs a
process-global subscriber backed by `tracing_subscriber::registry().with(...)`.
The call is explicit and idempotent after a successful install. If another
global tracing subscriber is already set, the helper raises `RuntimeError`
instead of replacing it.

Users building from source may disable tracing integration with
`cargo build --no-default-features`, or enable it explicitly with
`--features tracing-compat`. More advanced Rust callers should prefer the Rust
layer constructor so they can compose femtologging with additional subscriber
layers such as OpenTelemetry.

`FemtoLogger` can now dispatch a record to multiple handlers. Handlers implement
`FemtoHandlerTrait` and run their I/O on worker threads. The logger keeps its
handler list inside an `RwLock<Vec<Arc<dyn FemtoHandlerTrait>>>`, allowing
handlers to be added through `&self`. Calling `add_handler()` pushes another
reference into that list. When `log()` creates a `FemtoLogRecord`, it sends a
clone to each configured handler, ensuring thread‑safe routing via the
handlers' MPSC queues.

Handlers observe log records in the order they are attached. Adding a handler
while other threads are logging is safe—new handlers only receive records
logged after the addition completes. The `remove_handler()` method works through
`&self` as well and detaches a handler so it no longer receives subsequent
records.

Handlers manage worker threads; the logger simply forwards each record to every
handler. Callers may invoke a handler's `flush()` method to ensure queued
messages are written before dropping it.

The logger's `flush_handlers()` barrier also supplies its absolute deadline to
each Rust handler through `flush_until()`. Its default returns `false` without
calling `flush()`, so a legacy custom handler cannot make the logger caller
wait indefinitely. A custom handler must override `flush_until(context)` to opt
into barrier flushing and must return by the context's deadline. The logger
cannot preempt synchronous handler code that violates this contract. A
user-defined Python handler is different: the barrier calls the handler's
callable `flush` when it defines one (a missing or non-callable `flush` is an
opt-out), and does not consider its buffer drained unless that `flush`
confirms. The marker is admitted before the handler-list read lock is taken,
and that lock is released before callbacks run. Handler changes completed
before the snapshot are reflected in this barrier. A handler removed afterwards
remains alive for that flush; concurrent additions after the snapshot are
included by a later barrier. Concurrent flushes use the existing bounded queue
and create no helper workers. Shutdown that closes the queue before
acknowledgement produces `false`. In normal builds, logger drop waits only for
that logger's in-flight records for the bounded drain timeout; it does not join
the shared worker. A violating callback can keep that worker occupied after the
caller returns. Loom models join their logger-owned worker.

The Python binding exposes `get_flush_diagnostics()` for polling each logger's
fixed-cardinality attempt, confirmation, failure-stage and elapsed-time
counters. The returned keys have no logger, path or message dimensions, and the
relaxed-atomic snapshot may briefly combine values read at different instants.
Applications can export the counters through their own metrics adapter; shared
backend integration remains tracked by issue `#551`.

The `add_handler()` method is exposed through the Python bindings and can be
called on a shared logger instance. It verifies the provided object defines a
callable `handle(logger, level, message)` method and raises `TypeError` if the
check fails. Built-in handlers like `FemtoStreamHandler` and `FemtoFileHandler`
pass automatically; custom classes must implement a compatible `handle` method.
