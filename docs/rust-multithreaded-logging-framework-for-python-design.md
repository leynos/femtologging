<!-- markdownlint-disable MD013 -->

# Femtologging: A High-Performance, Compile-Time Safe Logging Framework for Rust

## 1. Introduction

The Python standard library's `logging` module, while versatile, often presents
a performance bottleneck in high-throughput applications. `picologging` emerged
as a high-performance alternative, demonstrating significant speed improvements
(4-10x faster) by optimizing critical paths while maintaining API compatibility
with the standard `logging` module.This success highlights the demand for
logging solutions that prioritize speed without sacrificing familiar interfaces.

This report proposes the design and implementation philosophy for
"femtologging," a new logging library for Rust. Femtologging aims to draw
inspiration from `picologging`'s performance focus but will be architected from
the ground up to leverage Rust's unique strengths. The core emphasis will be on
compile-time safety, pervasive multithreading through the producer-consumer
pattern for all handler types, and an API that is both familiar to users of
CPython's `logging` module and idiomatic within the Rust ecosystem. The
objective is to create a logging framework that is not only exceptionally fast
and safe but also highly resilient and developer-friendly. This document
outlines the architectural principles, design choices, and a potential roadmap
for achieving these goals, focusing on replicating the functionality of common
CPython `logging` handlers within this new, robust paradigm.

## 2. Core Philosophy and Design Principles

The development of `femtologging` will be guided by a set of fundamental
principles designed to maximize its utility, performance, and safety within the
Rust ecosystem.

### 2.1 Compile-Time Safety as a Cornerstone

Rust's powerful type system and ownership model enable the detection of many
classes of bugs at compile time, including data races and use-after-free errors.
`femtologging` will embrace this by avoiding `unsafe` code wherever possible.
Any consideration of `unsafe` blocks, perhaps for highly specialized FFI
interactions or performance-critical custom data structures, would be subject
to rigorous justification and review, ensuring that safety guarantees are not
compromised. This commitment ensures that the logging framework itself does not
introduce instability into applications.

### 2.2 Pervasive Multithreading via Producer-Consumer

A central tenet of `femtologging` is the pervasive application of the
producer-consumer pattern for all log handling. Application threads (producers)
will do the minimal work necessary to create a log record and submit it to a
Multi-Producer, Single-Consumer (MPSC) channel. Dedicated consumer threads, one
per active handler, will then be responsible for formatting the log record and
performing the actual I/O (e.g., writing to a file, sending over a network).
This decoupling is critical:

- It minimizes the impact of logging I/O latency on application performance.
  Application threads can continue execution quickly after submitting a log
  message.

- It enhances resilience. If a logging destination becomes slow or temporarily
  unavailable, only the dedicated consumer thread for that handler is directly
  affected, not the application threads.

- It simplifies concurrency management for handler logic, as each consumer
  operates on its own queue and resources.

This architectural choice represents a significant departure from some CPython
handlers that might perform I/O operations directly in the calling thread,
especially if not wrapped by a `QueueHandler` and `QueueListener`. By making
this pattern universal,

`femtologging` aims for consistent high performance and robustness across all
handler types.

### 2.3 Uncompromising Performance

Inspired by `picologging`'s significant performance gains over standard Python
logging,

`femtologging` will strive for similar or even greater efficiency. This will be
achieved through several Rust-specific avenues:

- **Zero-cost abstractions:** Rust's trait system and generics allow for
  high-level abstractions that can compile down to highly efficient machine
  code.

- **Compile-time optimizations:** Features like compile-time log level filtering
  (discussed later) can eliminate entire log statements from release builds if
  they are below a configured threshold.

- **Efficient data structures and algorithms:** Careful selection of MPSC
  channel implementations and optimized formatting routines will be key.

- **Minimal overhead on the "hot path":** The code executed by application
  threads to log a message will be kept as lean as possible.

### 2.4 API Familiarity and Rust Idioms

While drawing conceptual parallels with CPython's `logging` module for ease of
adoption by developers familiar with it,

`femtologging` will be designed as an idiomatic Rust library. This involves:

- Leveraging Rust traits for extensibility (e.g., custom formatters, filters).

- Employing Rust's robust error handling mechanisms (e.g., `Result<T, E>`).

- Utilizing macros for ergonomic and efficient logging calls.

- Adhering to Rust API design guidelines, such as the builder pattern for
  constructing complex objects.

The goal is to create an API that feels natural to Rust developers while
retaining the conceptual clarity of Python's logging components.

## 3. Architecture Overview

`femtologging` will be structured around several key components, facilitating a
clear and efficient flow of log data from application code to its final
destination.

### 3.1 Key Components

The primary components of the `femtologging` system include:

- `FemtoLogger`**:** The main interface for application code to emit log
  messages. It will manage log levels and dispatch `FemtoLogRecord`s to the
  appropriate MPSC channels for configured handlers. Log calls will likely be
  mediated through macros.

- `FemtoLogRecord`**:** An immutable data structure representing a single
  logging event. It will encapsulate all necessary information, such as the log
  level, message, arguments, source code location (file, line number),
  timestamp, and thread ID. Critically, `FemtoLogRecord` instances must be
  `Send` and `Sync` to be safely transmitted across threads. This ensures that
  once a record is created, its data is fixed and can be processed by a
  consumer thread without race conditions. The data within the record,
  particularly user-provided arguments, will also need to adhere to these trait
  bounds if they are to be processed in their original form by the consumer;
  otherwise, they may need to be pre-formatted into strings by the producer.
  For Python bindings, exception and stack data must be captured on the
  producer thread and serialized into a Rust-owned, versioned payload so
  consumer threads never retain Python objects or frames.

- `FemtoHandler` **Trait and Implementations:** A trait defining the contract
  for log handlers. Concrete implementations (e.g., `FemtoFileHandler`,
  `FemtoSocketHandler`) will each run their logic in a dedicated consumer
  thread, receiving `FemtoLogRecord`s from an MPSC channel.

- `FemtoFormatter` **Trait and Implementations:** A trait for converting a
  `FemtoLogRecord` into a string representation. A default formatter will be
  provided, but users can implement custom formatters.

- `FemtoFilter` **Trait and Implementations:** A trait for providing
  fine-grained control over which log records are processed. The accepted
  direction in [ADR 0003](./adrs/adr-0003-python-stdlib-filter-parity.md) is
  phased parity for Python standard library callback filters on loggers and the
  root logger, while preserving Rust-native filters for low-overhead cases.

### 3.2 The Producer-Consumer Data Flow

The logging process will follow these steps:

1. **Log Invocation:** Application code calls a logging macro (e.g.,
   `femtologging::info!("message", key = value)`).

2. **Level Check:** The macro or `FemtoLogger` performs an efficient check
   against the configured log level. If the message's level is insufficient,
   processing stops, incurring minimal overhead.

3. `FemtoLogRecord` **Creation:** If the level check passes, a `FemtoLogRecord`
   is created on the producer thread, capturing the message, arguments, and
   contextual information. Any requested exception or stack payload is captured
   and serialized at this stage.

4. **Filter Evaluation and Enrichment (Producer-Side):** The logger applies its
   configured filters after the level check and before queueing. This includes
   Rust-native filters and, per
   [ADR 0003](./adrs/adr-0003-python-stdlib-filter-parity.md), phased support
   for Python callback filters. Any filter-provided enrichment is persisted
   into Rust-owned record metadata before asynchronous dispatch.

5. **Channel Send:** The accepted `FemtoLogRecord` is sent through one or more
   MPSC channels to the consumer threads associated with the active handlers
   for that logger. The choice of MPSC channel implementation is critical for
   performance and will be discussed further. Implementations like `flume` or
   `thingbuf::mpsc` offer different trade-offs in terms of speed, blocking
   behaviour, and features.

   The logger tracks how many records are dropped when the queue is full. The
   running count is available via `FemtoLogger.get_dropped()` for tests and
   dashboards, and a rate-limited warning surfaces the total periodically.

6. **Consumer Receive:** Each handler's dedicated consumer thread blocks on its
   MPSC channel waiting for `FemtoLogRecord`s.

7. **Formatting:** The record is formatted into a string using the handler's
   configured `FemtoFormatter`.

8. **Output:** The formatted string is written to the target destination (e.g.,
   file, socket, console) by the consumer thread.

#### Flush barrier states

`FemtoLogger.flush_handlers()` is a barrier over the same queue. It queues a
marker behind every record the logger has already accepted, then snapshots the
attached handlers before allowing the worker to run their callbacks. Because
the marker travels through the bounded queue, the call can fail before the
worker ever sees it, and the states below distinguish that from a worker that
saw the marker but did not answer.

For screen readers: the following state diagram shows a `flush_handlers()` call
resolving its dispatch state and checking the handler list. With handlers, it
queues a marker before taking the flush snapshot, then waits for the worker to
drain earlier records and flush that snapshot. With no handlers but records in
flight, it queues a shard-wide drain marker instead, so work another logger has
already queued on the same shard can delay it. The Python path then reacquires
the interpreter. It succeeds only when the worker and every deadline-aware
handler confirm before the shared deadline. It fails if dispatch-state
resolution, snapshot-lock acquisition, marker enqueue, worker flush,
acknowledgement or interpreter reacquisition is not confirmed by the shared
deadline, if the worker has exited, or if a handler reports failure or does not
implement the deadline-aware contract. PyO3 must reacquire the interpreter
before returning to Python; CPython controls that handoff, so it can delay the
Python return beyond the Rust barrier deadline.

```mermaid
stateDiagram-v2
    [*] --> ResolveDispatchState
    ResolveDispatchState --> CheckHandlers: state available before deadline
    ResolveDispatchState --> Failed: worker unavailable or deadline expired
    CheckHandlers --> EnqueueMarker: handler attached
    CheckHandlers --> WaitForShardDrain: no handlers, work in flight
    CheckHandlers --> ReacquireInterpreter: no handlers, no in-flight work, Python caller
    CheckHandlers --> Succeeded: no handlers and no in-flight work, Rust caller
    WaitForShardDrain --> ReacquireInterpreter: drain acknowledged, Python caller
    WaitForShardDrain --> Succeeded: shard drain marker acknowledged, Rust caller
    WaitForShardDrain --> Failed: drain deadline expires
    EnqueueMarker --> SnapshotHandlers: marker admitted
    EnqueueMarker --> Failed: queue full until deadline or worker exited
    SnapshotHandlers --> DrainEarlierRecords: read lock acquired before deadline
    SnapshotHandlers --> Failed: lock unavailable at deadline
    DrainEarlierRecords --> FlushHandlers: earlier records complete
    DrainEarlierRecords --> Failed: worker does not reach marker in time
    FlushHandlers --> AwaitAcknowledgement: every opted-in handler confirms
    FlushHandlers --> Failed: unsupported, failed, or late handler flush
    AwaitAcknowledgement --> ReacquireInterpreter: worker confirms in time, Python caller
    AwaitAcknowledgement --> Succeeded: worker confirms in time, Rust caller
    AwaitAcknowledgement --> Failed: acknowledgement deadline expires
    ReacquireInterpreter --> Succeeded: interpreter reacquired by deadline
    ReacquireInterpreter --> Failed: interpreter reacquired after deadline
    Succeeded --> [*]
    Failed --> [*]
```

_Figure 1: States of a `flush_handlers()` barrier, from resolving the dispatch
state through marker admission, snapshotting, worker-side flushing and
acknowledgement to reacquiring the interpreter, with the transitions on which
it fails._

One absolute deadline begins before dispatch-state resolution. Resolving that
state, marker enqueue, handler-list lock acquisition, worker acknowledgement,
and every handler flush consume the same budget. Built-in handlers also cap
their waits at their shorter configured timeout. An empty registry skips the
handler marker. If that logger still has records in flight, it queues a
shard-wide drain marker instead; because that marker is ordered behind every
job already on the shard, another logger's queued work delays it and can make
the flush time out. Otherwise, the handler marker is enqueued before the
handler list is cloned under a deadline-bounded read lock, so queue
backpressure never holds the registry lock or an unqueued handler snapshot. The
caller that clones the snapshot owns that read lock and drops it before it
signals a start gate, which the worker waits on, so the worker cannot begin
callbacks while the registry lock is still held. Handler changes completed
before the snapshot are reflected in this barrier; a removal after the snapshot
does not cancel it. The marker keeps the handler alive until the worker
releases it. A late handler destructor runs on the worker, not on the flush
caller. Additions after the snapshot participate in the next barrier.
Concurrent calls each use their own deadline and bounded queue marker; the
logger creates no helper threads or unbounded task queue. Once the worker
exits, marker insertion fails and the barrier returns `false`.

In a normal build, workers belong to the process-wide dispatch pool. Dropping a
logger waits only for its own in-flight records, up to the bounded drain
timeout, and does not join the shared worker. If an opted-in handler violates
its deadline, its callback may keep that worker occupied after the flush caller
returns `false` and after the logger is dropped; the queued snapshot retains
the handler until the callback returns. Synchronous arbitrary code cannot be
preempted. Loom models use logger-owned workers and join them during cleanup.

Python-facing `flush_handlers()` releases the GIL across marker admission,
snapshot acquisition, worker processing, and acknowledgement. The Rust method
itself does not acquire or release the GIL; native callers that already hold it
must release it if queued Python work needs the interpreter. PyO3 must
reacquire the interpreter before returning to Python. CPython controls that
handoff, so interpreter contention can delay the Python return beyond the Rust
barrier deadline. If the handoff completes late, the result is `false`,
although the Python call itself cannot return until CPython makes the
interpreter available.

Built-in handler workers can log synchronous warnings around their own flush
acknowledgements. The drop count a flush marker carried is reported before the
marker is acknowledged, in every handler, so a caller that observes the flush
succeed cannot return before the report it carried has been emitted. Other
worker warnings keep their existing order: file-handler flush failures are
logged before the handler acknowledges, while socket connection warnings and
stream flush-error warnings follow their acknowledgements. A
pre-acknowledgement callback is part of the handler's deadline-bounded flush
and can make the logger barrier return `false`; a logging backend slow enough
to consume the remaining budget turns the acknowledgement into a timeout. If
one of those callbacks takes the interpreter, PyO3 may wait to reacquire it
before returning to Python; a late handoff changes the result to `false`,
though CPython does not bound the Python return itself.

Each logger also keeps fixed-cardinality counters for flush attempts,
confirmations, terminal failure stages and five elapsed-time buckets. Recording
uses relaxed atomics and does not invoke a logging or warning callback on the
caller path. Python callers can poll the per-logger snapshot with
`FemtoLogger.get_flush_diagnostics()`; its stable keys contain no logger name,
path or message dimensions. The snapshot is best-effort because its counters
are read independently, and callers remain responsible for exporting them to a
shared metrics backend. The exporter work remains in
[#551 telemetry](https://github.com/leynos/femtologging/issues/551).

The barrier carries one purpose-shaped deadline context from dispatch
resolution through marker enqueue, handler snapshotting, acknowledgement and
handler flushes. The production clock samples `Instant`; each controllable lock
or channel wait receives only the remaining duration. This also bounds waiting
for a concurrent fork/rebind reservation. Tests inject clock samples into the
same orchestration path; real locks and channels remain real and receive the
durations sampled from that clock.

The `FemtoHandlerTrait::flush_until()` default fails closed: it returns `false`
without calling legacy synchronous `flush()`. Existing custom handlers that
implement only `flush()` therefore never block the `flush_handlers()` caller;
they must explicitly opt in by overriding `flush_until()`. An opted-in handler
is required to honour the supplied deadline and return `false` if completion is
not confirmed. The logger runs that callback on its existing worker, so even a
misbehaving synchronous override cannot hold the `flush_handlers()` caller past
its deadline. Synchronous arbitrary code still cannot be preempted: a handler
that violates the contract can occupy the shared worker after the caller
returns. Logger drop waits only for the logger's own in-flight records for the
bounded drain timeout; it does not join the process-wide worker. Loom models
join their logger-owned workers. The logger creates no helper threads or
detached flush tasks, and concurrent markers remain bounded by the existing
queue capacity. A built-in handler is flushed through its native
implementation. A user-defined Python handler is called back into Python, and
its own `flush` confirms it when it returns `None` or a truthy value. A handler
with no callable `flush` opts out and is treated as successfully flushed, as a
handler with nothing to flush; any other falsy return reports failure. A
handler that buffers must drain that buffer in `flush`.

### 3.3 `FemtoLogRecord` Structure

A `FemtoLogRecord` will contain at least the following fields:

- `level`: The severity level of the log message (e.g., `DEBUG`, `INFO`,
  `WARNING`, `ERROR`, `CRITICAL`).

- `message_template`: The raw format string or message.

- `args`: Captured arguments for the message template, potentially as a
  collection of `Box<dyn Any + Send>` or pre-formatted strings/values.

- `module_path`: The module path where the log call originated.

- `filename`: The source file name.

- `line_number`: The line number in the source file.

- `timestamp`: The time the log record was created.

- `thread_id`: The ID of the thread that created the log record.

- `thread_name`: The name of the thread that created the log record (if
  available).

- `key_values`: A collection of structured key-value pairs provided at the log
  call site.

- `exception_payload`: Optional structured exception payload containing the
  exception type, message, stack frames, and chained causes.

- `stack_payload`: Optional structured stack payload containing frames and
  code context for `stack_info`.

- `payload_schema_version`: Optional version marker for the structured
  exception and stack payload schema.

The exception and stack payloads are captured from Python 3.12+ `traceback`
structures on the producer thread. Each frame should include filename, line
number, end-line number, column offsets, function name, optional source line,
and a serialized snapshot of local variables where available. Exception
payloads should encode chaining (`cause`, `context`, and `suppress_context`),
`__notes__`, and exception groups.

These contextual fields are grouped within a `RecordMetadata` struct. Each
`FemtoLogRecord` owns its metadata, keeping the main record lightweight. Future
fields can be added without altering the core API.

This structure ensures all relevant information is captured once and passed
efficiently to consumer threads.

#### Exception and stack payload schema (Python 3.12-3.14)

The schema mirrors the data exposed by `traceback.TracebackException` and
`traceback.StackSummary` in Python 3.12+:

- `ExceptionPayload` models both normal exceptions and `BaseExceptionGroup`.
  For non-group exceptions, `exceptions` is empty.
- `cause`, `context`, and `suppress_context` preserve standard exception
  chaining semantics, while `notes` captures `__notes__`.
- `StackFrame` captures `lineno`, `end_lineno`, `colno`, and `end_colno` to
  preserve the positional ranges introduced in Python 3.11 and carried forward
  through 3.14.

#### FemtoSocketHandler Implementation Update

The production handler now serializes `FemtoLogRecord` values to MessagePack
and frames them with a four-byte big-endian prefix before writing to the
socket. The consumer thread manages connection establishment and reconnection
with configurable exponential backoff (base, cap, reset-after, and deadline),
and the builder exposes TCP, IPv4/IPv6, and Unix domain transports. TLS is
optional via `native-tls`, with the builder controlling SNI and an opt-in
insecure mode for tests. The TCP stream now applies the connect timeout as a
temporary read/write deadline during TLS handshakes so stalled peers cannot
block shutdown, and clears the deadline once the handshake completes. Python
bindings mirror these options, splitting connect and write timeouts and
allowing frame size overrides so `dictConfig` and fluent APIs use the same
knobs. Runtime failures surface as handler errors while rate-limited warnings
document dropped frames without spamming stderr. Additional parity-focused
tests (e.g. TLS handshake failure scenarios) remain on the roadmap but the core
transport, framing, and reconnection behaviour is now implemented end to end.

Rust callers configure jitter timings through a `BackoffOverrides` helper
passed to `SocketHandlerBuilder::with_backoff`. Python callers supply the same
configuration via the `BackoffConfig` PyO3 class, keeping the builder method
signature compact while still allowing per-field overrides.

```mermaid
classDiagram
    class SocketHandlerBuilder {
        +with_tcp(host: str, port: int): SocketHandlerBuilder
        +with_unix_path(path: str): SocketHandlerBuilder
        +with_connect_timeout_ms(timeout: int): SocketHandlerBuilder
        +with_write_timeout_ms(timeout: int): SocketHandlerBuilder
        +with_max_frame_size(size: int): SocketHandlerBuilder
        +with_tls(domain: str | None = None, insecure: bool = False): SocketHandlerBuilder
        +with_backoff(config: BackoffConfig): SocketHandlerBuilder
        +as_dict(): dict[str, object]
        +build(): FemtoSocketHandler
    }
    class BackoffConfig {
        base_ms: int | None
        cap_ms: int | None
        reset_after_ms: int | None
        deadline_ms: int | None
    }
    class FemtoSocketHandler {
        +handle(record: FemtoLogRecord): Result
        +flush(): bool
        +close(): void
    }
    class SocketHandlerConfig {
        capacity: usize
        connect_timeout: Duration
        write_timeout: Duration
        max_frame_size: usize
        transport: SocketTransport
        backoff: BackoffPolicy
        warn_interval: Duration
    }
    class SocketTransport {
    }
    class TcpTransport {
        host: String
        port: u16
        tls: Option~TlsOptions~
    }
    class UnixTransport {
        path: PathBuf
    }
    class TlsOptions {
        domain: String
        insecure_skip_verify: bool
    }
    class BackoffPolicy {
        base: Duration
        cap: Duration
        reset_after: Duration
        deadline: Duration
    }
    SocketHandlerBuilder --> "1" FemtoSocketHandler : build()
    SocketHandlerBuilder --> "1" SocketHandlerConfig
    SocketHandlerConfig --> "1" SocketTransport
    SocketTransport <|-- TcpTransport
    SocketTransport <|-- UnixTransport
    TcpTransport --> "0..1" TlsOptions
    SocketHandlerConfig --> "1" BackoffPolicy
    FemtoSocketHandler --> "1" SocketHandlerConfig
```

#### FemtoHTTPHandler Design

`FemtoHTTPHandler` sends log records to an HTTP server, following the
producer-consumer architecture established by `FemtoSocketHandler`. The design
must balance three drivers:

1. **FemtoSocketHandler implementation pattern** – reuse the worker-thread
   model, `BackoffPolicy`, rate-limited warnings, and builder conventions.
2. **CPython `logging.HTTPHandler` behaviour** – maintain parity where sensible
   to ease migration from the standard library.
3. **Standard HTTP client best practices** – connection pooling, proper status
   code handling, and idiomatic request construction.

##### CPython Parity Reference

CPython's `logging.handlers.HTTPHandler` provides the following interface:

| Constructor Parameter | Description                                              |
| --------------------- | -------------------------------------------------------- |
| `host`                | Server address, optionally including port (`host:port`)  |
| `url`                 | Target endpoint path for log messages                    |
| `method`              | HTTP verb; defaults to `'GET'`                           |
| `secure`              | Boolean enabling HTTPS                                   |
| `credentials`         | Tuple `(userid, password)` for HTTP Basic authentication |
| `context`             | `ssl.SSLContext` for custom TLS configuration            |

Key methods:

- **`mapLogRecord(record)`** – Converts a `LogRecord` to a dictionary. The
  default returns `record.__dict__`; subclasses override to customize payload.
- **`emit(record)`** – Calls `mapLogRecord`, URL-encodes the result via
  `urllib.parse.urlencode`, and transmits via GET or POST.

Notable behaviour: the handler ignores any `Formatter` set via
`setFormatter()`; formatting is controlled entirely through `mapLogRecord`.

##### Resolved Design Decisions

The following questions were resolved during implementation. Each decision
balances the three drivers listed above.

<!-- markdownlint-disable MD056 -->

| Question                           | Decision                                                        | Rationale                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ---------------------------------- | --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Serialization format**           | URL-encoded (default), JSON via `.with_json_format()`           | URL-encoded matches CPython `logging.HTTPHandler` for migration parity. JSON is opt-in for modern HTTP APIs via the builder.                                                                                                                                                                                                                                                                                                                  |
| **HTTP client library**            | `ureq` 3.4 with its default `rustls` and `gzip` features        | Blocking model matches `FemtoSocketHandler` worker-thread pattern. Lightweight, no async runtime dependency. Rustls with bundled WebPKI roots is what the handler already used under ureq 2.                                                                                                                                                                                                                                                  |
| **Connection management**          | `ureq::Agent` with keep-alive pooling                           | Agent maintains the connection pool across requests and is created once per worker thread and reused for the handler's lifetime.                                                                                                                                                                                                                                                                                                              |
| **Retry semantics by status code** | 2xx success, 429/5xx retryable, 4xx permanent failure           | Follows HTTP semantics. 429 (rate limit) and 5xx (server error) trigger backoff retry. 4xx (client error) drops record without retry. Network errors are retryable.                                                                                                                                                                                                                                                                           |
| **`mapLogRecord` equivalent**      | Field filtering via `.with_record_fields(["name", "msg", ...])` | Configuration-driven approach is simplest and covers the common use case. The full record is serialized by default; specifying fields limits output. Future work may add a Python callable for custom transforms.                                                                                                                                                                                                                             |
| **Authentication methods**         | Basic, Bearer, and custom headers                               | `.with_basic_auth(user, password)`, `.with_bearer_token(token)`, and `.with_headers(dict)` cover CPython parity (Basic) and modern APIs (Bearer). Custom headers allow arbitrary `Authorization` schemes.                                                                                                                                                                                                                                     |
| **Timeout granularity**            | Split connect/write (mirrors `FemtoSocketHandler`)              | `.with_connect_timeout_ms()` and `.with_write_timeout_ms()` provide per-phase control. Defaults are 5 seconds to connect and 30 seconds per attempt, set by the handler. ureq 3 checks its global timeout in every phase, so connection establishment is bounded by `write_timeout` as well: a `connect_timeout` larger than `write_timeout` fails sooner than under ureq 2, and the verdict is unchanged.                                    |
| **Redirect handling**              | `max_redirects(0)` with an in-crate chain                       | ureq 3's follower reads the redirect body before it decides, which turned a stalled 307/308 body into a retryable transport error. The transport walks the chain itself, applying the ureq 2 rules: four redirects are followed, the fifth is a transport failure, and no response body is ever read. Each hop gets only the time left in the attempt's timeout, so a chain cannot multiply it, and the pooled agent is reused for every hop. |
| **Endpoint handling**              | Stored as configured, parsed per request target                 | `url::Url` parses and percent-encodes the endpoint when each request is built, which is what ureq 2 did. The builder validates the endpoint once, so an unparsable URL fails at build time rather than on every attempt.                                                                                                                                                                                                                      |

<!-- markdownlint-enable MD056 -->

##### Implemented Architecture

The handler follows this structure:

- **Producer-consumer model**: Application threads enqueue `HttpCommand` values
  (variants: `Record`, `Flush`, `Shutdown`) via a bounded MPSC channel; a
  dedicated worker thread processes commands and performs HTTP I/O.
- **Backoff and retry**: Reuse `BackoffPolicy` from `FemtoSocketHandler` for
  transient failures (network errors, 5xx responses). Permanent failures (4xx)
  do not trigger retry.
- **Redirects and bodies**: The agent runs with `max_redirects(0)` and
  `max_redirects_will_error(false)`; `redirect::next_hop` walks the chain
  in-crate, and the worker never reads a response body, redirect or final.
- **TLS/HTTPS**: Support secure connections with optional certificate
  verification bypass for testing, mirroring `FemtoSocketHandler`'s TLS options.
- **Builder pattern**: `HTTPHandlerBuilder` implementing `HandlerBuilderTrait`,
  exposing URL, method, authentication (Basic, Bearer, or custom headers),
  timeouts (`connect_timeout`, `write_timeout`), and backoff configuration.
- **Python bindings**: Mirror builder methods in Python; integrate with
  `dictConfig` and `basicConfig`.

```mermaid
classDiagram
    class HTTPHandlerBuilder {
        +with_url(url: str): HTTPHandlerBuilder
        +with_method(method: str): HTTPHandlerBuilder
        +with_basic_auth(username: str, password: str): HTTPHandlerBuilder
        +with_bearer_token(token: str): HTTPHandlerBuilder
        +with_headers(headers: dict): HTTPHandlerBuilder
        +with_header(key: str, value: str): HTTPHandlerBuilder
        +with_capacity(capacity: int): HTTPHandlerBuilder
        +with_connect_timeout_ms(timeout: int): HTTPHandlerBuilder
        +with_write_timeout_ms(timeout: int): HTTPHandlerBuilder
        +with_backoff(overrides: BackoffOverrides): HTTPHandlerBuilder
        +with_json_format(): HTTPHandlerBuilder
        +with_record_fields(fields: list): HTTPHandlerBuilder
        +build(): FemtoHTTPHandler
    }
    class FemtoHTTPHandler {
        +handle(record: FemtoLogRecord): Result
        +flush(): bool
        +close(): void
    }
    class HTTPHandlerConfig {
        capacity: usize
        url: String
        method: HTTPMethod
        auth: AuthConfig
        headers: HashMap~String, String~
        connect_timeout: Duration
        write_timeout: Duration
        backoff: BackoffPolicy
        format: SerializationFormat
        record_fields: Option~Vec~String~~
    }
    class HTTPMethod {
        <<enumeration>>
        GET
        POST
    }
    class AuthConfig {
        <<enumeration>>
        None
        Basic~username, password~
        Bearer~token~
    }
    class SerializationFormat {
        <<enumeration>>
        UrlEncoded
        Json
    }
    HTTPHandlerBuilder --> "1" FemtoHTTPHandler : build()
    HTTPHandlerBuilder --> "1" HTTPHandlerConfig
    FemtoHTTPHandler --> "1" HTTPHandlerConfig
    HTTPHandlerConfig --> "1" HTTPMethod
    HTTPHandlerConfig --> "1" AuthConfig
    HTTPHandlerConfig --> "1" SerializationFormat
    HTTPHandlerConfig --> "1" BackoffPolicy
```

For screen readers: The following class diagram outlines the log record
structure, including optional exception and stack payloads with a schema
version marker.

```mermaid
classDiagram
    class FemtoLogRecord {
        +String logger
        +String level
        +String message
        +RecordMetadata metadata
        +Option~ExceptionPayload~ exception_payload
        +Option~StackTracePayload~ stack_payload
        +Option~u16~ payload_schema_version
        +new(logger: &str, level: &str, message: &str) FemtoLogRecord
        +with_metadata(logger: &str, level: &str, message: &str, metadata: RecordMetadata) FemtoLogRecord
    }
    class RecordMetadata {
        +String module_path
        +String filename
        +u32 line_number
        +SystemTime timestamp
        +ThreadId thread_id
        +Option~String~ thread_name
        +BTreeMap~String, String~ key_values
        +default() RecordMetadata
    }
    class ExceptionPayload {
        +String type_name
        +String module
        +String message
        +Vec~String~ args_repr
        +Vec~String~ notes
        +Vec~StackFrame~ frames
        +Option~ExceptionPayload~ cause
        +Option~ExceptionPayload~ context
        +bool suppress_context
        +Vec~ExceptionPayload~ exceptions
    }
    class StackTracePayload {
        +Vec~StackFrame~ frames
    }
    class StackFrame {
        +String filename
        +u32 lineno
        +Option~u32~ end_lineno
        +Option~u32~ colno
        +Option~u32~ end_colno
        +String function
        +Option~String~ source_line
        +Option~BTreeMap~String, String~~ locals
    }
    FemtoLogRecord --> RecordMetadata : has a
    FemtoLogRecord --> ExceptionPayload : optional
    FemtoLogRecord --> StackTracePayload : optional
    ExceptionPayload --> StackFrame : frames
    StackTracePayload --> StackFrame : frames
```

_Figure 2: `FemtoLogRecord` structure with optional exception and stack
payloads aligned to Python 3.12-3.14 traceback data._

### 3.4 Handler Implementation Strategy

`femtologging` will provide Rust equivalents for common CPython `logging`
handlers, each operating with its own producer-consumer MPSC queue and
dedicated consumer thread. This ensures that the performance and resilience
benefits of the producer-consumer model are consistently applied.

<!-- markdownlint-disable MD056 -->

**Table 1: Core CPython Handlers and** `femtologging` **Equivalents**

| CPython `logging` Handler  | `femtologging` Equivalent       | Brief Description                                                                                                                                                                    | Key CPython Features to Replicate                                                                          |
| -------------------------- | ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------- |
| `StreamHandler`            | `FemtoStreamHandler`            | Logs to an I/O stream (e.g., `stdout`, `stderr`). The consumer thread writes formatted records to the stream.                                                                        | Stream selection (default `stderr`), terminator customization.                                             |
| `FileHandler`              | `FemtoFileHandler`              | Logs to a disk file. The consumer thread manages file I/O.                                                                                                                           | Filename, mode (append/overwrite), encoding, delayed open.                                                 |
| `RotatingFileHandler`      | `FemtoRotatingFileHandler`      | Logs to a file, with rotation based on size. The consumer thread handles the rotation logic.                                                                                         | `maxBytes`, `backupCount`, file renaming scheme.                                                           |
| `TimedRotatingFileHandler` | `FemtoTimedRotatingFileHandler` | Logs to a file, with rotation based on time intervals. The consumer thread delegates each rollover to `TimedFileRotationStrategy`, which owns the deadline and the filesystem steps. | `when`, `interval`, `backupCount`, `utc`, `atTime`.                                                        |
| `SocketHandler`            | `FemtoSocketHandler`            | Sends log records over a TCP or Unix domain socket. The consumer thread manages socket connection and data transmission (pickled/serialized records).                                | Host, port, TCP/Unix socket, reconnection logic, pickling/serialization of `FemtoLogRecord`.               |
| `HTTPHandler`              | `FemtoHTTPHandler`              | Sends log records to an HTTP server (GET or POST). The consumer thread makes HTTP requests.                                                                                          | Host, URL, method (GET/POST), secure (HTTPS), credentials, `mapLogRecord` equivalent for data preparation. |

<!-- markdownlint-enable MD056 -->

Each `FemtoHandler` implementation will encapsulate the logic for its specific
output mechanism within its consumer thread, ensuring that I/O operations do
not block application threads. The choice of MPSC channel (e.g., bounded,
unbounded, lock-free) will be a configurable aspect, potentially per handler,
to allow fine-tuning based on expected log volume and performance
characteristics. For instance, `crossbeam-channel` is a popular choice, but
alternatives like `flume` claim higher performance in some scenarios and offer
asynchronous capabilities, while `thingbuf` focuses on lock-free MPSC channels
built on a lock-free queue. The selection directly impacts throughput and
latency. For the early experimental release, `femtologging` defaults to a
bounded `crossbeam-channel` with a capacity of 1024 records. This guards
against unbounded memory growth when producers outpace the consumer thread.
Later versions may expose the channel type and capacity as configuration
options.

#### Timed rotation boundary

`FemtoTimedRotatingFileHandler` keeps only the handler in
`rust_extension/src/handlers/timed_rotating/handler.rs`: the writer the worker
owns, the handler's lifecycle, and the seeding decisions that need the active
file. About 258 lines of rotation logic moved out of that module into
`rotation_strategy.rs`, with `rollover_schedule.rs` (the injectable
`RotationClock` and the single deadline), `schedule.rs` (the cadence rules),
`rotation_steps.rs` (rename, writer swap and unwinding), `rotation_store.rs`
(the filesystem seam) and `backup_retention.rs` (pruning) alongside it.
`core.rs` keeps only the `TimedRotationConfig` the handler constructor takes,
so every module is well inside the repository's 400-line per-module cap. The
extraction is structural rather than cosmetic: each module has one reason to
change, and a rotation can be driven at a chosen instant through a scripted
clock and file store instead of by arranging a directory that fails a rename at
the right moment.

### 3.5 Handler flush at the Python boundary

`FemtoLogger.flush_handlers()` reaches the handler behind the Python wrapper,
not only the dispatch shard. The calling thread enqueues a barrier job behind
the records already queued for its shard, then waits for the worker's
acknowledgement; the worker flushes every configured handler as part of that
job. The handler callbacks therefore run on the shard worker, not on the
calling thread. A built-in handler is flushed through its native
implementation; a user-defined handler is asked to flush through its own
`flush` method, which lets a buffering handler persist its records and runs on
the worker with the interpreter attached. Handlers are attempted while budget
remains: an earlier failure does not stop the ones after it, but handlers left
when the deadline expires are not flushed, and a callback still running at the
deadline completes on the worker after the caller has returned. A missing or
non-callable `flush` counts as success, a `None` return counts as success, any
other return value is read for its truthiness, and a raised exception is
reported as failure. The warning gives a bounded failure category and, except
for a user-defined handler's own flush failure, whose fixed message already
identifies it as custom, the handler kind; the exception text is never recorded.

## 4. Leveraging Rust's Strengths

Rust offers a unique combination of features that are particularly well-suited
for building a high-performance, safe logging library. `femtologging` will
capitalize on these capabilities.

### 4.1 Ownership, Borrowing, and Lifetimes for Inherent Safety

Rust's core principles of ownership, borrowing, and lifetimes will be
fundamental to `femtologging`'s design. These mechanisms provide compile-time
guarantees against common concurrency pitfalls like data races and dangling
pointers, without needing a garbage collector.

- **Ownership** ensures that each piece of data (like a `FemtoLogRecord` or a
  buffer within a handler) has a clear owner, preventing ambiguous state or
  concurrent modification issues.

- **Borrowing rules** (one mutable reference or multiple immutable references)
  will be enforced by the compiler, ensuring that shared data (e.g.,
  configuration, shared state within a handler if any) is accessed safely.

- **Lifetimes** ensure that references do not outlive the data they point to,
  which is crucial when passing data between threads or managing resources
  within handlers.

These features allow for the construction of complex concurrent systems with a
high degree of confidence in their memory safety.

### 4.2 `Send` and `Sync` Traits for Thread Safety

The `Send` and `Sync` marker traits are Rust's way of indicating whether a type
can be safely transferred across thread boundaries or accessed concurrently
from multiple threads, respectively.

- `Send`: A type `T` is `Send` if it is safe to move a value of type `T` to
  another thread. `FemtoLogRecord` instances must be `Send` to be passed from
  producer threads to consumer threads via MPSC channels.

- `Sync`: A type `T` is `Sync` if it is safe to share a reference `&T` across
  multiple threads. Configuration objects or shared resources within
  `femtologging` (e.g., an `Arc` holding the current global log level) would
  need to be `Sync`.

The compiler automatically derives these traits if all constituent parts of a
type are also `Send` or `Sync`. By ensuring that all data structures involved
in inter-thread communication or shared access satisfy these traits,
`femtologging` guarantees thread safety at a fundamental level. For instance,
if a `FemtoLogRecord` contains user-supplied data, that data itself must be
`Send` if it's to be passed raw to the consumer. If not, it must be converted
to a `Send`-able representation (e.g., a `String`) on the producer side.

### 4.3 Macros for Ergonomic and Safe Logging

Rust's macro system provides powerful tools for metaprogramming, allowing for
the creation of expressive and efficient logging APIs. `femtologging` will use
macros (likely `macro_rules!`) as the primary interface for logging calls,
similar to the `log` crate or `tracing`.

Key features of `femtologging` macros will include:

- **Automatic Capture of Source Location:** Macros can automatically insert
  `file!()`, `line!()`, and `module_path!()` information into the
  `FemtoLogRecord`, reducing boilerplate for the user.

- **Log Level Support:** Macros like `info!(...)`, `warn!(...)`, `debug!(...)`
  will correspond to different log levels.

- **Ergonomic Structured Data Logging:** A key goal is to make structured
  logging intuitive. The macros should support syntax like:
  `info!(target: "network", "Request received from {}", client_ip; request_id = "123", user_agent = agent_string);`
  This allows for both a formatted message and arbitrary key-value pairs.

- **Compile-Time Format String Checks:** Rust macros can parse format strings
  and arguments at compile time, ensuring that the number and types of
  arguments match the format specifiers, preventing runtime formatting errors.

- **Minimal Performance Overhead:** Log level checks can be performed
  efficiently within the macro or by inlined logger code. If a log level is
  disabled (especially via compile-time filtering), the macro can expand to
  nothing or a minimal check, ensuring near-zero cost for disabled log
  statements.

The design of these macros must carefully consider how structured data is
captured. If arbitrary values are logged (e.g., `user_id = current_user.id()`),
and these values are to be processed by the consumer thread, they must be
`Send`. A pragmatic approach, often better for developer experience, is to
allow non-`Send` values if they are formatted into strings (using their
`Display` or `Debug` implementations) directly within the macro on the producer
thread. The `FemtoLogRecord` would then store these pre-formatted key-value
strings or potentially `Box<dyn Display + Send + Sync>` objects if more
flexibility is needed for the formatter. This affects the design of
`FemtoLogRecord`'s argument storage and the capabilities of the
`FemtoFormatter`.

Procedural macros, such as those demonstrated by the `logcall` crate for
logging function entry/exit and arguments/return values, could also be
considered as an extension for more specialized, attribute-based logging tasks,
although the core logging calls will likely rely on declarative macros for
simplicity and widespread applicability.

### 4.4 Commitment to Avoiding `unsafe` Code

Reiterating the principle from section 2.1, the library will strive to be
implemented entirely in safe Rust. The benefits of Rust's safety guarantees are
too significant to compromise lightly. If a situation arises where `unsafe`
code seems necessary for an extreme optimization (e.g., interacting with a
platform-specific API via FFI for a specialized handler, or implementing a
highly custom lock-free data structure not available in existing crates), it
would require substantial justification, thorough review for soundness, and
clear documentation of the invariants that must be upheld.

A powerful aspect of Rust that aligns with the performance goals is the ability
to perform compile-time log filtering. Similar to how `slog` allows for setting
maximum log levels via Cargo features (e.g., `max_level_info`,
`release_max_level_warn`),

`femtologging` should adopt this. This means that log statements below the
compiled-in maximum level can be entirely stripped from the binary by the
compiler. This goes beyond a simple runtime check, resulting in truly zero
performance overhead for those disabled log statements. This is a distinct
advantage Rust can offer over typical Python logging, which primarily relies on
runtime level checks.

## 5. Optimizing for Performance

Achieving performance comparable to or exceeding `picologging` requires
meticulous attention to detail in several key areas of

`femtologging`'s design.

### 5.1. Minimizing Overhead at the Log Call Site (The "Hot Path")

The code executed on an application thread (producer) when a logging macro is
called must be extremely efficient. This "hot path" involves several steps:

- **Efficient Level Checking:** This is the first gate. The check to determine
  if a log message should be processed must be very fast, typically involving
  an atomic load of the current effective log level for the logger.

- **Lazy Argument Evaluation/Formatting:** Arguments to logging calls,
  especially those involving complex computations or string formatting, should
  only be evaluated if the log level is enabled. Macros are crucial here, as
  they can wrap argument expressions in closures or conditional blocks that are
  only executed if the level check passes.

- `FemtoLogRecord` **Creation:** If a record is to be generated, its
  construction must be swift. This means avoiding complex logic or allocations
  on the hot path if they can be deferred to the consumer thread. The
  `FemtoLogRecord` should ideally be designed for quick population. Pooling
  `FemtoLogRecord` objects could be an advanced optimization for extreme
  scenarios to reduce allocation overhead, but it introduces significant
  complexity (e.g., managing pool lifecycles, thread-local pools) and should be
  considered carefully.

- **Channel Send:** The send operation on the MPSC channel, which transfers the
  `FemtoLogRecord` to the consumer thread, must be highly optimized. Lock-free
  or low-contention concurrent queues are essential. The performance of
  `picologging`'s `QueueHandler` underscores the importance of this step.

The richness of context captured automatically (like module, line number,
thread ID) also contributes to hot path overhead. While compile-time constants
like `module_path!`, `file!`, and `line!` have minimal runtime cost once
compiled in, runtime acquisitions like thread IDs or high-resolution timestamps
do have a cost. `slog`, for example, emphasizes contextual key-value pairs.

`femtologging` must balance the richness of automatically captured context with
performance. Essential, cheap-to-acquire context fields should be part of the
core `FemtoLogRecord`. More expensive or optional dynamic context should be
handled by macros in such a way that their evaluation occurs only if the log
level is active.

### 5.2. Strategies for Efficient Log Record Formatting and Serialization

Once a `FemtoLogRecord` reaches a consumer thread, efficient processing remains
important:

- **Deferred record layout:** Handler workers combine the owned message text
  with record fields and perform output formatting. Message interpolation is
  distinct: the proposed Python argument API in §6.6 materializes messages on
  the caller after the level check, before workers receive the final text. Rust
  macros and bridges retain their existing caller-side message rendering; the
  synchronous default return rendering also remains on the caller.

- **Optimized** `FemtoFormatter`**:** The default string formatter (and any
  custom implementations) should use efficient string building techniques.
  Rust's `write!` macro into a pre-allocated buffer (e.g.,
  `String::with_capacity` or a pooled buffer) or specialized string formatting
  libraries can be significantly faster than naive string concatenation. The
  substantial speedup of `picologging`'s `Formatter().format()` (18-19x faster
  than the standard library's) indicates that this is a prime area for
  optimization.

- **Efficient Serialization for Network Handlers:** For handlers like
  `FemtoSocketHandler` and `FemtoHTTPHandler` that transmit log records over a
  network, the choice of serialization format and library is critical. While
  `serde` is the de facto standard for serialization in Rust, the specific
  format (e.g., JSON, MessagePack, Protocol Buffers) will impact both
  serialization speed and payload size. Benchmarking different
  `serde`-compatible formats will be necessary to choose the best default or
  offer configurable options.

### 5.3. Impact of MPSC Channel Choice on Throughput and Latency

The MPSC channel is the backbone of `femtologging`'s producer-consumer
architecture. The choice of implementation directly affects how quickly
producers can offload log records and how efficiently consumers can receive
them.

Table 2: Comparison of Potential Rust MPSC Channel Implementations

| Crate               | Key Features                                                                                                                                           | Performance Profile (General)                                                                                           | Async Support                                                     | Send/Sync Handled | Notes                                                                                                                   |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- | ----------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `std::sync::mpsc`   | Part of standard library, basic blocking MPSC.                                                                                                         | Generally slower than specialized crates, can be a bottleneck under high load.                                          | No (blocking only).                                               | Yes.              | Baseline, likely not performant enough for `femtologging`'s goals.                                                      |
| `crossbeam-channel` | Highly optimized, bounded & unbounded, `select!` macro. Offers both blocking and `try_` operations.                                                    | Very fast for many workloads, widely used. Uses spinlocks which can be an issue in low-traffic, many-channel scenarios. | Limited native async; often wrapped or used in blocking contexts. | Yes.              | A strong contender for synchronous handlers.                                                                            |
| `flume`             | Claims to be faster than `std::sync::mpsc` and sometimes `crossbeam-channel`. Bounded, unbounded, rendezvous. `Send + Sync + Clone` Senders/Receivers. | High performance, designed for speed and flexibility.                                                                   | Yes, `async` send/recv methods available. Can mix sync and async. | Yes.              | Excellent choice, especially if async handlers are a future goal. Good for batching via `try_iter`.                     |
| `tokio::sync::mpsc` | Designed for asynchronous programming within the Tokio runtime. Bounded channel.                                                                       | Optimized for async contexts, performance tied to Tokio's scheduler.                                                    | Yes (primary design).                                             | Yes.              | Ideal if `femtologging` aims for deep integration with Tokio-based applications.                                        |
| `async-channel`     | Similar to `crossbeam-channel` but with a focus on async. Bounded & unbounded.                                                                         | Good performance in async scenarios.                                                                                    | Yes (primary design).                                             | Yes.              | Another strong option for async handlers.                                                                               |
| `thingbuf::mpsc`    | Lock-free MPSC channel built on `ThingBuf` (a lock-free queue). Supports static allocation.                                                            | Potentially very low latency due to lock-free nature.                                                                   | Asynchronous and blocking versions available.                     | Yes.              | Interesting for minimizing contention, especially with many producers. Static allocation is a niche but useful feature. |

The selection should be based on benchmarking various channel types under
realistic load patterns (e.g., bursty traffic, sustained high volume, many
producers to one consumer). The ability to configure different channel types or
parameters (like boundedness) per handler might also be a valuable advanced
feature.

### 5.4. Potential for Batching Log Messages in Consumer Threads

To further optimize I/O operations, consumer threads can process log records in
batches rather than one by one.

- **Concept:** Instead of a consumer thread calling `recv()` and processing a
  single `FemtoLogRecord`, it could attempt to retrieve multiple records from
  its MPSC channel (e.g., using `try_iter()` offered by `flume` or by looping
  `try_recv()` until a certain number of messages are collected or a small
  timeout occurs).

- **Benefits:**

  - **Amortized I/O Costs:** For file or network handlers, batching allows
    multiple log messages to be written with a single system call (e.g., one
    `write()` for several lines to a file, or one network packet for multiple
    log events). This significantly reduces per-message I/O overhead.

  - **Reduced Lock Contention:** If the underlying I/O resource (e.g., a shared
    file handle, though less common with dedicated consumer threads) requires
    locking, batching reduces the frequency of lock acquisitions.

  - **Improved Network Throughput:** Sending larger, batched payloads can be
    more efficient for network handlers than many small, individual
    transmissions.

- **Implementation:** The consumer loop in each handler would be modified to
  accumulate records into a temporary buffer before processing the entire
  batch. Channels like `flume` provide convenient iterators (`recv_iter()`,
  `try_iter()`) that can simplify batch collection.

- **Trade-off:** Batching introduces a small amount of latency for individual
  messages, as they might wait in the consumer's local buffer for the batch to
  fill or for a timeout to expire before being written to the final
  destination. This trade-off (throughput vs. individual message latency)
  should be configurable (e.g., batch size, batch timeout).

[ADR 0004](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md)
formalizes the analysis of batching strategies. The chosen direction is
drain-loop batching with `crossbeam-channel` `try_recv()` (Option A).
Drain-loop batching preserves zero added latency under light traffic while
amortizing I/O costs under sustained load.

Roadmap item 2.3.4 extends that choice to real writes. The file and stream
workers collect a drained batch into a bounded segment — at most 64 records and
256 KiB of completed formatted bytes — and submit it through stable
`Write::write_vectored` via the completion helper in
`rust_extension/src/handlers/batch_io.rs`. The helper advances by the accepted
byte count rather than replaying a prefix, so a short write is safe on writers
that implement only the scalar fallback as well as on real files. The earlier
plan to buffer a contiguous `Vec<u8>` and call `write_all` was superseded
before implementation; `write_all_vectored` remains unstable and is not used.

A file rotation strategy that inspects each record keeps the per-record path:
`RotationStrategy::groups_records()` defaults to `false`, and only `NoRotation`
opts into grouped submission. Periodic file flushing still counts completed
records, so the flush points are identical to the per-record path. The stream
handler automatically flushes a submitted segment only when at least one record
completed. A wholly failed segment causes no automatic flush, though an
explicit flush command is still attempted. This means a record may wait until
the drain that collected it submits the segment. HTTP, socket, and
logger-dispatch batching remain separate roadmap items.

Historical measurements from 2026-12-10 used the preloaded gated benchmark
(256-byte records, capacity 64 against 1, file interval 64, 50 Criterion
samples, a one-shot before-receive gate, and exact-content checks). Its stream
results remain separate evidence: the round-three lower confidence bound was
positive in all three pairs, with gains of +179.6% to +355.2%. The file arm used
`BufWriter<CountingFile>`, whose vectored-write path differs from the required
production `BufWriter<std::fs::File>` stack. Its reported +8.7% to +225.0% is
diagnostic evidence only; the earlier lower-load file results (+4.9% to +14.8%
in two pairs and −20.4% to −3.3% in one) are diagnostic for the same reason.

The registered production-stack set on 2026-12-16 failed acceptance. The file
95% confidence intervals (point estimates) for pairs 01–03 were −7.78% to
+7.07% (+0.54%), −1.17% to +15.20% (+5.02%), and −90.79% to −88.99% (−89.99%).
Stream intervals were +204.03% to +225.85% (+214.79%), +221.48% to +236.62%
(+229.15%), and −71.44% to −66.52% (−69.20%). All registered pairs are retained
without load-based exclusion. File lower bounds were non-positive in all three;
the first two stream pairs passed and the third failed. The set did not meet
the criterion requiring positive lower bounds in both workloads for all pairs.
The summary and raw evidence are recorded in the ExecPlan.

A later bounded `strace` diagnostic observed 12 `write` calls for capacity one
and 4 `writev` calls for capacity 64, with 69,120 accepted bytes in each arm.
This confirms the syscall pattern but does not establish throughput improvement.

Dynamic filtering, while a desirable feature for operational flexibility, also
has performance implications. If filters are complex or numerous, evaluating
them on the hot path for every log call can add overhead. CPython's `logging`
allows filters on both loggers and handlers. The current
[ADR 0003](./adrs/adr-0003-python-stdlib-filter-parity.md) scope prioritizes
logger and root filter parity first, including Python callback filters, while
handler-level parity remains out of scope for that decision.

If `femtologging` supports dynamically changing filters, the mechanism for
accessing and evaluating the current filter set must be highly efficient (for
example, using an `Arc<Vec<Box<dyn FemtoFilter + Send + Sync>>>` accessed via
an atomic read or a `RwLock` for updates). The primary level check should
always precede any filter evaluation to short-circuit as early as possible. For
very common filter criteria, more advanced techniques like pre-calculated
bitmasks or bloom filters might be considered, though this adds complexity.

## 6. API Design and Developer Experience

A successful logging library must not only be performant and safe but also
intuitive and pleasant to use. `femtologging` aims to strike a balance between
API familiarity for those coming from Python's `logging` and the idiomatic
practices of Rust development.

### 6.1. Balancing API Familiarity with Rust Idioms

To ease adoption, especially for developers with a Python background,
`femtologging` will use recognizable names for core concepts:

- **Core Components:** `Logger`, `Handler`, `Formatter`, `Filter`, `LogRecord`.

- **Logging Methods:** While actual logging will likely occur via macros (e.g.,
  `info!(...)`, `warn!(...)`), the conceptual methods they invoke on a `Logger`
  instance are similar to Python's `logger.info(...)`.

- **Handler Naming:** Handler types will echo CPython's naming convention, such
  as `FileHandler`, `SocketHandler`, `RotatingFileHandler`.

Simultaneously, the API will be thoroughly Rust-idiomatic:

- **Traits for Extensibility:** Core functionalities like formatting
  (`FemtoFormatter`), filtering (`FemtoFilter`), and handling (`FemtoHandler`)
  are defined by traits, allowing users to implement custom behaviours. For
  Python parity, logger and root filters also accept Python callables and
  `logging.Filter`-style objects; these are evaluated on the producer thread,
  and accepted enrichment fields are copied into Rust-owned metadata before
  asynchronous dispatch.

- **Rust Error Handling:** Operations that can fail (e.g., handler construction
  due to I/O errors, configuration parsing) will return `Result<T, E>`,
  enabling robust error management.

- **Macros for Conciseness:** As discussed, macros will be the primary interface
  for emitting log messages, providing a concise and powerful syntax.

- **Strong Typing:** Rust's type system will be leveraged throughout the API to
  ensure correctness and provide excellent compiler feedback.

- **Builder Pattern:** For constructing complex objects like handlers or the
  main `femtologging` configuration, the builder pattern will be used to
  provide a clear, fluent, and discoverable API.

A common consideration in Rust logging libraries is the "global vs. instance"
logger pattern. CPython's `logging.getLogger()` provides access to a global
(or, more accurately, hierarchical) logger registry. In Rust, global mutable
state is often discouraged for reasons of explicitness and testability.
Libraries like

`slog` encourage passing `Logger` instances explicitly, which can be verbose.
Conversely,

`log` and `tracing` typically use global macros that dispatch to a globally
configured subscriber or logger. `femtologging` will likely adopt a hybrid
approach:

- It will provide convenient static logging macros (e.g.,
  `femtologging::info!(...)`) that dispatch to a globally initialized and
  configured `femtologging` system. This offers ease of use similar to the
  `log` crate.

- The underlying `FemtoLogger` objects and the central dispatcher could still be
  accessible for more advanced use cases, such as fine-grained control in
  specific modules or easier mocking during testing.

**Migration guidance for picologging adopters.** Familiar names do not imply
identical behaviour, so the project documents the differences rather than
leaving an adopter to discover them. The
[picologging migration guide](picologging-migration-guide.md) pairs each
familiar surface with what femtologging actually does, classifies the work by
obligation, and backs every claim with an executed example. The strategy is
deliberately bounded:

- The guide is documentation and verification, not an API-parity programme. It
  authorizes no compatibility wrapper, renamed export, or behaviour change to
  make a picologging idiom keep working.
- Replacing `import picologging as logging` with a femtologging import is not a
  migration strategy, because the two libraries differ in return values,
  message arguments, handler interfaces, level inheritance, and delivery
  guarantees. The guide states where a call must change instead of implying
  that the import alone suffices.
- Target-side examples run in the ordinary suite against the extension;
  source-side examples run against a separately provisioned picologging
  interpreter, because picologging is not a project dependency. Both sides of a
  Before/After pair are executed, so neither can drift from what it claims.
- The guide separates what is observed locally from what is guaranteed:
  `flush_handlers()` returning `True` establishes that a handler finished, not
  that a remote endpoint acknowledged a record or that a write is durable.

This keeps the deliverable proportionate: the observable differences an adopter
must act on are documented and checked, while runtime architecture and the
public API remain unchanged.

### 6.2. Logging Macros: The Primary User Interface

The logging macros are central to the developer experience. As outlined in
section 4.3, they will support:

- Log levels (e.g., `debug!`, `info!`, `warn!`, `error!`; `trace!` and
  `critical!` remain planned but are not part of the current shipped macro
  surface).

- Automatic capture of source code location (`file!`, `line!`, `module_path!`).

- Ergonomic structured logging with key-value pairs (e.g.,
  `info!("User {} logged in", user.name; user_id = user.id, ip_address = "127.0.0.1");` ).

- Compile-time validation of format strings and arguments.

Implemented baseline (roadmap item 3.4.2):

- Rust-facing macros are exposed as `femtolog_debug!`, `femtolog_info!`,
  `femtolog_warn!`, and `femtolog_error!`.
- Each macro supports both message-only calls and structured fields:
  `femtolog_info!(logger, "accepted"; request_id = 42, user = "alice")`.
- A scoped context stack can be pushed/popped on the producer thread; macro
  records automatically merge active context with inline key-values.
- Inline key-values take precedence over scoped context keys when collisions
  occur.
- Merged key-values are persisted into `RecordMetadata.key_values` before the
  record is queued to consumer threads.

Python logging follows a separate path: `FemtoLogger.py_log` captures and
validates the active task-local `ContextVar` fields and explicit `extra`
fields, then stores them in record metadata. It does not merge Rust
thread-local context. Rust macros and the `log` and `tracing` bridges merge
Rust scoped context when creating their records.

**Figure: Asynchronous dispatch with task-local context.**

For screen readers: this sequence diagram shows that `FemtoLogger` captures and
validates Python task-local context and explicit `extra` fields, records them in
`FemtoLogRecord` metadata, enqueues the record, and returns to the Python
caller. A worker then dispatches that same record through `PyHandler` to the
built-in handler, where processing completes asynchronously.

```mermaid
sequenceDiagram
    participant Caller as PythonCaller
    participant Logger as FemtoLogger
    participant Context as PythonTaskContext
    participant Record as FemtoLogRecord
    participant Queue as RecordQueue
    participant Worker as ConsumerWorker
    participant Bridge as PyHandler
    participant Native as BuiltInHandler

    Caller->>Logger: FemtoLogger.log(...)
    Logger->>Context: read active ContextVar fields
    Context-->>Logger: task-local fields
    Logger->>Logger: convert and validate fields and extra
    Logger->>Record: with_metadata(python_fields)
    Logger->>Queue: enqueue(record)
    Logger-->>Caller: return
    Worker->>Queue: dequeue(record)
    Worker->>Bridge: handle(record)
    Bridge->>Native: handle(record)
    Native-->>Bridge: Result
    Bridge-->>Worker: Result
```

**Figure: Invalid logging context errors.**

For screen readers: this sequence diagram shows Python context conversion or
validation failing before record construction. `FemtoLogger` reports conversion
errors as `TypeError` and invalid context values as `PyValueError` to the
Python caller.

```mermaid
sequenceDiagram
    participant Caller as PythonCaller
    participant Logger as FemtoLogger
    participant Context as PythonTaskContext

    Caller->>Logger: emit log record
    Logger->>Context: read active ContextVar fields
    Context-->>Logger: task-local fields
    Logger->>Logger: convert and validate fields and extra
    Logger-->>Caller: TypeError or PyValueError
```

Inspired by `tracing::span!`,

femtologging could also offer span-like macros for logging the entry and exit
of a block of code, automatically including duration:

let result = info_span!("Processing request", request_id = id; { /\*… code… \*/
result_value });

This would create two log events, one at the beginning and one at the end of
the block, potentially with the duration of the block included in the exit
event.

### 6.3. Configuration API

Configuration is a critical aspect of any logging library. `femtologging` will
prioritize a robust programmatic API, with file-based configuration as a
potential future enhancement.

- Programmatic Configuration:

  A builder pattern will be the primary method for setting up femtologging.
  This provides type safety and discoverability. A hypothetical example:

  Rust

  ```rust
  use femtologging::{Config, FemtoLevel, FemtoFileHandler, MyCustomFormatter}; // Hypothetical types

  fn setup_logging() -> Result<(), Box<dyn std::error::Error>> {
      Config::builder()
         .default_level(FemtoLevel::Info)
         .add_handler(
              "file_handler_1", // Unique name for the handler
              FemtoFileHandler::builder()
                 .path("application.log")
                 .formatter(Box::new(MyCustomFormatter::new())) // Formatters are boxed trait objects
                 .level(FemtoLevel::Debug) // Handler-specific level
                 .build()?
          )
         .add_logger_config("my_app::network", FemtoLevel::Trace, vec!["file_handler_1"]) // Logger-specific config
         .build_and_init()?; // Initializes the global logging system
      Ok(())
  }

  ```

- Python

  Because Python is the primary target language for femtologging, a
  builder-style configuration API will also be exposed in the Python package.
  This mirrors the Rust builder semantics so developers can switch between
  languages without relearning the configuration model. The Python builder sits
  alongside helpers that replicate `basicConfig`, `dictConfig`, and
  `fileConfig`, but it remains the recommended approach for new applications.

  Current `dictConfig` support accepts declarative filter definitions (for
  example level and name forms). The accepted direction in
  [ADR 0003](./adrs/adr-0003-python-stdlib-filter-parity.md) extends this with
  phased support for standard library factory-based filter declarations (the
  `"()"` form), while preserving existing declarative behaviour.

  Factory entries are trusted-code-equivalent input: a dotted target is
  imported and resolved before invocation, and a direct callable is invoked
  without resolution. Reject them before `dictConfig` for lower-trust
  configuration, or use `allow_factories=False`. See the
  [filter factory trust boundary](users-guide.md#filter-factories-run-code).

  ```python
  from femtologging import Config, FileHandler, Formatter


  def setup_logging() -> None:
      (
          Config
          .builder()
          .default_level("INFO")
          .add_handler(
              "file_handler_1",
              FileHandler
              .builder()
              .path("application.log")
              .formatter(Formatter("%(message)s"))
              .level("DEBUG")
              .build(),
          )
          .add_logger_config("my_app.network", "TRACE", ["file_handler_1"])
          .build_and_init()
      )
  ```

  - File-Based Configuration (Considerations):

  CPython's logging module supports fileConfig (using an INI-like format) and
  dictConfig (often from JSON or YAML). In the Rust ecosystem, YAML (used by
  `log4rs`) and TOML are common choices for configuration files.

#### 6.3.1. Rotating file handler configuration decisions

- The rotating handler remains a thin wrapper around the file handler builder.
  Rotation thresholds live on `FemtoRotatingFileHandler`, while the worker
  thread owns the logic that evaluates when a rollover must occur.
- The worker evaluates the predicate
  `current_file_len + buffered_bytes + next_record_bytes > max_bytes` before
  each write. Because `writeln!` appends a newline, the byte count includes
  both payload and newline to mirror I/O.
- Measuring never flushes buffered data. When the predicate fires, the worker
  flushes once, swaps the live `BufWriter` onto an append handle so the
  original file descriptor can be closed, cascades existing backups (dropping
  the oldest if necessary), renames the just-closed log to `.1`, and finally
  opens a fresh base file before writing the new record. If opening the fresh
  file fails the append handle remains active so producers keep logging against
  a durable descriptor. Tests can trigger this path via the
  `_force_rotating_fresh_failure_for_test` hook, which is exposed to Python
  only when the extension is built with both `python` and the non-default
  `test-util` feature, and which flips a thread-safe toggle. The design keeps
  rotation non-blocking for producers whilst ensuring backup files remain
  consistent and compatible with Windows' rename semantics.
- `max_bytes == 0` and `backup_count == 0` disable rotation. Builder validation
  in Rust and the Python `HandlerOptions` mirror this rule, ensuring both
  values are set together and exposing the builder API as the canonical
  configuration surface in both languages.

  `tracing-logger-config` also demonstrates configuration via structs, implying
  `serde` for deserialization from files.

  Implementing file-based configuration involves:

  - Choosing a format (e.g., YAML, TOML).

  - Using `serde` for deserialization of the configuration structure.

  - A mechanism to map string identifiers in the config file (for handler types,
    formatter types, etc.) to actual Rust types. This often involves a
    registration pattern or extensive enum dispatch.

  The initial implementation opts for a pragmatic bridge: Python's
  `femtologging.fileConfig` now parses INI files via the Rust extension,
  rewrites them into a `dictConfig` dictionary, and feeds the builder API. This
  keeps the builder layer authoritative while enabling interoperable,
  file-based configuration for existing picologging-style deployments. Richer
  schemas (TOML, YAML, or serde-backed structures) remain future work once the
  builder ergonomics stabilize further.

### 6.4. Interoperability with the Rust Logging Ecosystem

Femtologging integrates with Rust logging facades so applications can route
Rust records into the same handler queues used by Python logging.

- log Crate Facade:

  The log crate is the most widely used logging facade in the Rust ecosystem.
  Many libraries use log::info!, log::warn!, etc., to emit log messages.
  Femtologging implements `log::Log` and exposes `setup_rust_logging()` to
  install its adapter as the process-wide logger.

#### 6.4.1 Implementation Strategy for log::Log

Femtologging already uses the `log` crate internally for diagnostics (e.g.,
`log::warn!` in `logger.rs`, `socket_handler/worker.rs`, and
`handlers/file/mod.rs`). A working test implementation exists at
`handlers/file/test_support.rs:22-39`, demonstrating the pattern. This pattern
will be generalized to create a reusable adapter that routes all `log` crate
records through femtologging's handler pipeline.

**Value Proposition:**

For hybrid Python/Rust applications, implementing `log::Log` provides unified
logging:

| Component                                       | Without `log::Log` | With `log::Log`    |
| ----------------------------------------------- | ------------------ | ------------------ |
| Python code using `femtologging.get_logger()`   | ✓ Logs to handlers | ✓ Logs to handlers |
| Rust code using `log::info!()`                  | ✗ Logs go nowhere  | ✓ Same handlers    |
| Rust dependencies (e.g., `native-tls`, `hyper`) | ✗ Silent           | ✓ Captured         |

**Level Mapping:**

The `log` crate defines five levels; femtologging adds a `Critical` level for
parity with Python's `logging.CRITICAL`. Since the `log` crate has no
equivalent, `log::Level::Error` maps to `FemtoLevel::Error`. Direct mapping
follows for all other levels:

| `log::Level` | `FemtoLevel` | Notes                                   |
| ------------ | ------------ | --------------------------------------- |
| Trace        | Trace        | Direct mapping                          |
| Debug        | Debug        | Direct mapping                          |
| Info         | Info         | Direct mapping                          |
| Warn         | Warn         | Direct mapping                          |
| Error        | Error        | `log` has no `Critical`; map to `Error` |

**Logger Resolution and Enablement:**

The `log::Record::target()` field typically contains the Rust module path (e.g.,
`my_app::network::client`). The bridge normalizes `::` separators to dots and
uses the resulting name as the exact target logger. It does not inherit levels
from parent loggers.

If the normalized name is a valid but unregistered target, `enabled()` uses the
default new-logger threshold (`INFO`). If it is invalid, the check uses the
registered root logger's threshold, or `INFO` when no root logger is
registered. The later `log()` call resolves the logger through the
Python-facing manager and retains its authoritative level check before dispatch.

**Python-Free Threshold Check:**

Each logger shares its live `AtomicU8` level with a separate threshold index.
`enabled()` normalizes and validates the target, reads the exact logger level
from that index, and compares it with the Rust record level. Unknown and
invalid targets use the fallback rules above. It does not acquire the GIL,
create a logger, call Python, or emit a diagnostic. Filters and handlers are
not part of this early decision, so an enabled record may still be rejected or
dropped during dispatch.

The process-wide `log::max_level()` is a conservative macro prefilter. It is
folded from the default threshold and all levels in the index, so it cannot
prevent the adapter from receiving a level that any valid target can accept.
The maximum is recomputed after adapter installation, logger-level changes,
registry commits, and manager reset. The level update and maximum publication
are serialized; registry updates take the manager lock before the index lock,
while maximum refresh reads the index without taking the manager lock.

**HTTP Transport Origin:**

HTTP handlers deliver on a dedicated worker thread. `ureq` reports DEBUG
diagnostics under `ureq.run`, `ureq.pool`, and `ureq.unversioned.resolver`;
with the bridge installed those records would otherwise route back to an HTTP
handler, and every delivery would manufacture more requests. The worker
therefore marks its OS thread as HTTP transport for the whole delivery
lifetime. The bridge captures that marker once at entry and attaches it to the
`FemtoLogRecord`. The marker survives filtering, handler-selection snapshots,
cloning, and parent propagation. Every HTTP handler silently discards a marked
record after its closed-handler check, so the record is not queued, warned
about, or counted as a drop, while non-HTTP handlers still receive it. The
bridge suspends the marker for the rest of its entry call, so filters,
formatters, and handler callbacks that log during dispatch emit application
records instead of inheriting the transport origin. The mechanism covers
bridge-produced records on a marked worker thread; it does not mark records
rebuilt in Python, records passed directly to the three-argument `handle`
method, or records delivered by socket handlers.

**GIL Acquisition and Error Handling:**

Only `log()` and `flush()` need Python access. `log()` attaches to Python after
the threshold check, resolves the target, checks the current level again, and
then queues the record. File handler `handle()`, `flush()`, and `close()`
calls, and stream handler `flush()` and `close()` calls, detach their waits
from the GIL. The `close()` bindings take only a shared PyO3 object borrow:
they extract owned shutdown state, release that borrow, and then detach, so
another Python thread can use the handler while the worker exits. Because the
shutdown state is shared, concurrent `close()` calls and a `close()` running
beside a detached `flush()` both wait on the same completion broadcast; a
closer that arrives after the worker has raised its completion signal returns
at once, and a repeated close stays safe. The file handler's two Python-facing
waits carry their own fixed deadlines rather than reusing the handler's write
or overflow timeout: `flush()` gives the enqueue and the acknowledgement one
second in total, and `close()` waits at most one second for the shared
completion signal. Neither deadline depends on the overflow policy. A `close()`
whose one-second deadline expires logs a warning and returns while the worker
may still be running, so a returned `close()` is not proof that the worker
stopped. The stream handler instead reuses its configurable `flush_timeout` for
both waits, as described under "Python-facing lifecycle waits" below.

These outcomes apply to Python access in `log()` and `flush()`; `enabled()`
uses no Python access and has no Python exception path. The expected failure
behaviour is:

| Scenario                          | Behaviour                                     |
| --------------------------------- | --------------------------------------------- |
| GIL acquisition succeeds          | Normal operation                              |
| GIL acquisition blocked           | Blocks until GIL is available (standard PyO3) |
| Python exception during `log()`   | Swallowed; log message silently dropped       |
| Python exception during `flush()` | Swallowed; flush is best-effort               |
| Rust panic in Python callback     | Caught by PyO3; converted to Python exception |

**Rationale for swallowing errors:** The `log::Log` trait methods return `()`
and cannot propagate errors. Logging infrastructure must not panic or disrupt
application flow. If a Python-side error occurs (e.g., handler I/O failure),
femtologging's internal error tracking (via handler metrics) records the
failure while the Rust caller continues uninterrupted.

**Thread Safety:** The GIL ensures serialized access to Python objects.
Consumer threads (which perform actual I/O) release the GIL during blocking
operations per the patterns in `docs/multithreading-in-pyo3.md`, so
`log::log()` calls from Rust do not contend with handler I/O.

**Python-facing lifecycle waits:** The Python bindings for the stream, file,
rotating-file, and timed-rotating-file handlers detach from the GIL for every
wait that can block on their worker. `handle()` parses the level and builds the
record while the interpreter lock is held, then detaches around the enqueue, so
a `"block"` or `"timeout:N"` policy parks only the calling thread; the enqueue
result becomes a Python exception after the detached region returns. The file,
rotating-file, and timed-rotating-file bindings share that shape and map a
delivery failure to `RuntimeError("Handler error: …")`; an invalid level is
refused with `ValueError` before the detached enqueue. The stream binding
enqueues with `try_send`, which never blocks: its `handle()` drops under
pressure instead of waiting, so it has no lock-holding wait to release and
stays attached. `flush()` detaches around the acknowledgement wait, and
`close()` copies the shared shutdown state under a scoped borrow that ends
before the detached wait. This keeps caller-side lifecycle waits distinct from
worker-side I/O and lets both a queued Python callable formatter and a callback
that re-enters the handler in its closed state make progress. Because the
stream and file-family shutdown state is shared rather than taken exclusively,
a close can start while another thread is blocked inside `handle()` or
`flush()`; concurrent closes and a close beside a detached flush wait on the
same completion. Only a closer whose wait does not time out observes that
completion; a timed-out closer returns without observing the signal or the
worker's state, and `close()` returns no status distinguishing the two.

The socket and HTTP bindings also enqueue with `try_send` and stay attached in
`handle()`, but their `close()` holds a mutable PyO3 borrow (`&mut self`) for
the whole wait. A close that overlaps a detached `flush()` or another `close()`
on the same object is refused by PyO3's borrow check with a `RuntimeError`
("Already borrowed") rather than queuing behind it, so call `flush()` before
`close()` and do not close from two threads at once. The wait still runs with
the GIL released; the refusal comes from the Rust borrow, not the interpreter
lock.

The bounds are family-specific rather than one global rule. The file family
uses fixed bounds that do not depend on the overflow policy: one second for the
flush, computed as a single deadline that covers both the enqueue and the
acknowledgement, so a flush command that takes most of that second to enqueue
leaves only the remainder to wait for the acknowledgement; and one second for
the close completion. The stream family reuses its configurable `flush_timeout`
(default one second) for both the flush acknowledgement and the close
completion, so raising that timeout lengthens both waits. Socket and HTTP share
the write-timeout-based single shutdown deadline described below.

**Wait observability:** Because a detached wait is invisible to another
thread's stack, each Python-facing wait on a file handler also records evidence
of what it did. The record is a fixed-key counter map plus the
`total_wait_micros` sum, the `max_wait_micros` maximum single wait and the
`waits_in_flight` gauge, exposed through `wait_diagnostics()`. It is
implemented in the `handlers/telemetry/` module, split so no one file carries
the whole surface: `outcome.rs` owns the closed outcome vocabulary,
`diagnostics.rs` owns the counters, the snapshot and the in-flight `WaitGuard`,
and `timer.rs` owns timing, `WaitScope` (which brackets the guard and the
timer) and the event contract. One counter per outcome keeps the cardinality
bounded: the snapshot keys are the outcome names plus the summed and maximum
wait durations and the gauge, never a logger name, path, message, payload, or
raw timeout value; the operation name and policy bucket appear only in the
optional trace event. The gauge is incremented before the detached section and
decremented by an RAII guard, so it returns to zero on the normal path and
while unwinding; a wait that never returns is exactly the state the gauge
exists to expose, since the outcome counters only move when a wait finishes.

With the `tracing-compat` feature each wait also emits one event on the
`femtologging::internal` target. That target is deliberately one the crate's own
`FemtoTracingLayer` ignores, so telemetry cannot feed wait outcomes back into
the logging pipeline: enabling it cannot produce a record that would record
another wait, and the recursion that would otherwise arise is ruled out by
construction rather than by a re-entrancy flag. The event is emitted after the
detached section returns, on the interpreter-owning thread, so a tracing
subscriber never has to attach to Python from a thread that holds no GIL. In a
build without `tracing-compat` the emit is a compiled no-op and the per-wait
cost is a counter update; the feature gate therefore decides whether the
observability is present, while `wait_diagnostics()` works in every build.

Two properties of that bound are easy to get wrong. `flush()` derives one
deadline and spends it on both waits: queueing the flush command on a channel
that may be full, then waiting for the worker's acknowledgement. Giving each
wait its own timeout would let one call take nearly twice the configured limit.
The deadline is measured on a clock injected through `HandlerConfig`, separate
from the rate limiter, so a test can script that clock and drive both waits
without sleeping. `close()` waits for the completion signal, which the worker
raises after its body ends and its writer and formatter have been dropped, and
does not join the thread. Joining would also wait for thread-local destructors,
which user code can make block, so the closer drops the join handle and
detaches the worker, which the operating system reclaims when it exits.
Completion proves that the worker body finished and its writer and formatter
were dropped, not that every record was delivered: a record dropped because the
queue was full, or a write that failed, still leaves the signal raised, because
the worker logs flush I/O errors rather than propagating them and a panic can
bypass the final flush. As with the other handlers, it is the completion
signal, not thread exit, that every closer waits on.

The socket and HTTP handlers reach the same guarantee by a different route,
because their workers make blocking network calls rather than waiting only on a
command channel. A close sent through that channel would queue behind the
backlog it is meant to cancel, and a worker inside a retry backoff or a stalled
`connect` would not read it until the record in hand had exhausted its budget.
Each of those handlers therefore shares a `ShutdownSignal` with its worker: a
phase (`Running`, `Draining { deadline }`, `Aborted`) with a condition variable
beside it, carrying no work of its own. The worker consults it between attempts
and uses `clamp` for every timeout it sets, so once a drain begins no new
attempt starts after the deadline and no started call outlasts what the budget
leaves.

The bound is on what a worker _starts_, not on what it has already started: no
`std` API cancels a blocking socket operation, so termination is the budget
plus one call already in flight when the deadline fell. Only timeout-bounded
calls started during draining receive that guarantee; an already-started
Unix-domain connect and TCP hostname resolution have no interruptible timeout
and can outlast the remaining budget, so an abandoned worker may live on after
`close()` returns. Everything still queued at the deadline is discarded and
counted rather than sent, and a frame that runs out of budget mid-write reports
how many of its bytes went out. Each handler's `close()` still runs on a single
deadline covering the signal, the command that requests an acknowledgement, the
acknowledgement itself, and the join. A worker that does not answer within it
is abandoned instead of joined; abandoning aborts the signal first, so the
detached worker cannot be told there is budget left past a deadline it has
already reached.

Both clock and condition variable are seams. Deadline queries read an injected
monotonic clock that production sets to `Instant::now` and tests replace with a
manual clock, so a boundary is a value a test chooses rather than a race
against the host's scheduler. This is separate from the rate-limited warner's
clock, which reports milliseconds since its own construction and so cannot
express an absolute deadline.

**flush() Behaviour:**

`FemtoLogger.flush_handlers()` is a per-logger processing barrier. It queues a
marker behind that logger's in-flight records, waits for the worker to
acknowledge it, then invokes each attached handler's flush mechanism. The
barrier reports that the queued records were offered to their handlers, not
that every handler accepted them: a handler that rejects a record is logged and
the worker carries on, so the barrier can still be acknowledged and the method
still return `True`. A logger with no work in flight skips the marker and does
not wait for unrelated shard work. Its Python wrapper releases the GIL across
the blocking wait so Python handlers can run.

Resolving the dispatch, enqueueing the flush marker, waiting for its
acknowledgement, and flushing each attached handler are all measured against
one two-second deadline, so a slow stage leaves less budget for the rest rather
than restarting a timeout. A synchronous Python `flush` callback runs to
completion on the shard worker, so it can overrun that deadline; it does not
extend it, and the caller reports the failure rather than waiting for a later
stage. The method returns `True` when the worker acknowledges the marker in
time and every handler flush succeeds, and `False` when dispatch resolution,
marker enqueue, acknowledgement, or a handler flush fails.

`send_handler_snapshot_until()` copies the handler list under the read guard
and releases the guard before the snapshot is sent to the worker, which then
calls `flush_until()` on every entry. A failing handler does not short-circuit
the loop: later handlers are still flushed, and the sequence reports the first
failure. The snapshot preserves attachment order, and because one handler's
`flush()` can change state a later handler observes, the aggregate result can
depend on that order.

For `log::Log::flush`, `FemtoLogAdapter` snapshots the registered logger
references under the `MANAGER` read guard, releases the guard, then detaches
each logger's blocking flush. This avoids holding the manager lock while a
Python callback needs the GIL. The bridge ignores each boolean flush result to
honour the trait's `()` return contract.

Handler flushes use each handler's own mechanism:

- **Best-effort guarantee:** Once the barrier succeeds, `flush()` invokes every
  attached handler, even after one reports failure, and does not apply a second
  global timeout after the logger barrier. If the barrier times out or its
  queue has closed, no handler flush is attempted. A native handler's flush is
  bounded by its own configurable timeout (defaulting to the handler's write
  timeout); a custom Python handler's `flush()` runs directly and may block
  indefinitely, because the two-second barrier timeout does not bound it.
- **Buffered handlers:** Handlers using `BufWriter` (e.g., `FemtoFileHandler`,
  `FemtoRotatingFileHandler`) flush their internal buffers to the underlying
  file descriptor.
- **Network handlers:** `FemtoSocketHandler` flushes its write buffer to the
  socket. If the socket is disconnected, flush returns without error (the
  disconnection is already tracked via handler metrics).
- **Stream handlers:** `FemtoStreamHandler` flushes stdout/stderr via the
  standard library's `Write::flush()`.
- **Error handling:** Individual handler flush failures are logged internally
  and do not prevent other handlers from being flushed. The method returns `()`
  per the `log::Log` trait contract.
- **Interaction with producer-consumer:** The logger barrier drains records
  queued ahead of its marker on the shard. Because the marker uses the same
  queue as those records, the worker processes them before acknowledging the
  barrier; the detached caller then flushes the attached handlers once it
  observes that acknowledgement.

```mermaid
classDiagram
    class Log {
        <<trait>>
        +enabled(metadata)
        +log(record)
        +flush()
    }

    class FemtoLogAdapter {
        +enabled(metadata)
        +log(record)
        +flush()
    }

    class FemtoLevel {
        <<enum>>
        Trace
        Debug
        Info
        Warn
        Error
    }

    class FemtoLogRecord {
        +logger_name: String
        +level: FemtoLevel
        +message: String
        +module_path: String
        +filename: String
        +line_number: u32
        +with_metadata(logger_name, level, message, metadata)
    }

    class RecordMetadata {
        +module_path: String
        +filename: String
        +line_number: u32
        +Default()
    }

    class Manager {
        +get_logger(py, name)
        +flush_all_handlers(py)
    }

    class ThresholdIndex {
        +registered_logger_level(name)
        +registered_logger_levels()
    }

    class PythonLogger {
        +is_enabled_for(level)
        +dispatch_record(record)
    }

    class SetupModule {
        +setup_rust_logging()
    }

    Log <|.. FemtoLogAdapter
    FemtoLogAdapter --> Manager
    FemtoLogAdapter --> ThresholdIndex
    Manager --> PythonLogger
    Manager --> ThresholdIndex
    FemtoLogAdapter --> FemtoLogRecord
    FemtoLogRecord --> FemtoLevel
    FemtoLogRecord --> RecordMetadata
    SetupModule ..> FemtoLogAdapter
    SetupModule ..> Manager
```

```mermaid
sequenceDiagram
    actor PythonApp
    participant PythonFemtoLogging as Python_femtologging
    participant PyO3Bridge as Rust_PyO3_module
    participant FemtoLogCompat as FemtoLogAdapter
    participant RustLog as log_crate
    participant Manager as Manager
    participant FemtoLogger
    participant LoggerWorker
    participant Handler

    PythonApp->>PythonFemtoLogging: import femtologging
    PythonApp->>PythonFemtoLogging: setup_rust_logging()
    PythonFemtoLogging->>PyO3Bridge: call setup_rust_logging
    PyO3Bridge->>FemtoLogCompat: setup_rust_logging()
    FemtoLogCompat->>FemtoLogCompat: install_global_logger()
    FemtoLogCompat->>RustLog: set_logger(FemtoLogAdapter)
    RustLog-->>FemtoLogCompat: Result
    FemtoLogCompat->>ThresholdIndex: read registered levels and default
    FemtoLogCompat->>RustLog: set_max_level(conservative maximum)
    FemtoLogCompat-->>PyO3Bridge: Ok or RuntimeError
    PyO3Bridge-->>PythonFemtoLogging: return
    PythonFemtoLogging-->>PythonApp: return

    rect rgb(230,230,250)
        participant RustComponent
        RustComponent->>RustLog: log::info!("hello")
        RustLog->>FemtoLogCompat: log(record)
        FemtoLogCompat->>Manager: get_logger(normalized_target)
        Manager-->>FemtoLogCompat: FemtoLogger or root
        FemtoLogCompat->>FemtoLogger: is_enabled_for(level)
        FemtoLogger-->>FemtoLogCompat: bool
        alt enabled
            FemtoLogCompat->>FemtoLogRecord: construct with metadata
            FemtoLogCompat->>FemtoLogger: dispatch_record(record)
            FemtoLogger->>FemtoLogger: passes_all_filters(record)
            FemtoLogger->>Handler: dispatch_to_handlers(record)
        else not_enabled
            FemtoLogCompat-->>RustLog: return
        end
    end

    rect rgb(230,230,250)
        PythonApp->>PythonFemtoLogging: logger.flush_handlers()
        PythonFemtoLogging->>PyO3Bridge: flush_handlers() (releases GIL)
        PyO3Bridge->>FemtoLogger: detach and flush logger
        FemtoLogger->>LoggerWorker: enqueue flush marker
        LoggerWorker->>Handler: deliver records queued before marker
        Handler-->>LoggerWorker: callback complete
        LoggerWorker-->>FemtoLogger: acknowledge marker
        FemtoLogger->>Handler: flush attached handlers
        Handler-->>FemtoLogger: flush result(s)
        FemtoLogger-->>PyO3Bridge: return flush result
        PyO3Bridge-->>PythonApp: return flush result
    end

    rect rgb(230,230,250)
        RustComponent->>RustLog: log::Log::flush()
        RustLog->>FemtoLogCompat: flush()
        FemtoLogCompat->>Manager: snapshot logger references under read guard
        Manager-->>FemtoLogCompat: references (guard released)
        loop each logger
            FemtoLogCompat->>FemtoLogger: detach and flush logger
            FemtoLogger->>LoggerWorker: enqueue flush marker
            LoggerWorker->>Handler: deliver records queued before marker
            Handler-->>LoggerWorker: callback complete
            LoggerWorker-->>FemtoLogger: acknowledge marker
            FemtoLogger->>Handler: flush attached handlers
            Handler-->>FemtoLogger: flush result(s)
            FemtoLogger-->>FemtoLogCompat: flush result (counted on failure)
        end
        FemtoLogCompat-->>RustLog: return
    end
```

**Initialization Options:**

The logger must be set after femtologging's `Manager` is initialized. Options
include:

1. **Automatic** – Set during Python module initialization (`#[pymodule]`)
2. **Explicit** – Expose `setup_rust_logging()` callable from Python
3. **Feature-gated** – Control via an optional Cargo feature

The recommended approach is explicit initialization via a Python-callable
function, giving applications control over when the bridge is activated.

`setup_rust_logging()` is idempotent: once femtologging installs the global
Rust logger, repeated calls are no-ops. If a different global logger is already
installed, the call raises `RuntimeError` and femtologging does not override
the existing configuration.

**Cargo Feature Scope (`log-compat`):**

The `log-compat` feature is a **Rust-side Cargo feature only**. It controls
whether the `FemtoLogAdapter` and `setup_rust_logging()` function are compiled
into the extension module. The feature is not surfaced through Python packaging
or `pip install` extras because:

- The integration is transparent to Python consumers; they simply call
  `femtologging.setup_rust_logging()` if the feature was enabled at build time.
- Python wheels are pre-built with features baked in. The default distribution
  will include `log-compat` enabled. Users building from source can disable it
  via `--no-default-features` if they want a smaller binary.
- There is no runtime Python feature flag; attempting to call
  `setup_rust_logging()` when `log-compat` is disabled raises `AttributeError`.

To enable/disable during development:

```bash
# Enable (default):
cargo build --features log-compat

# Disable:
cargo build --no-default-features
```

The feature name `log-compat` was chosen over alternatives like `log-bridge` or
`rust-log` for consistency with similar ecosystem conventions (e.g.,
`tracing-log`).

**Mutual Exclusivity:**

The `log` crate permits only one global logger. Setting femtologging as the
logger prevents simultaneous use of other Rust logging backends (e.g.,
`env_logger`). This is acceptable since:

- The Python application controls initialization
- Femtologging is the intentional backend for unified logging

**Comparison with tracing::Layer (Phase 3):**

| Aspect                | `log::Log` (Phase 2)       | `tracing::Layer` (Phase 3)        |
| --------------------- | -------------------------- | --------------------------------- |
| Adoption              | Older, near-universal      | Growing, especially in async code |
| Features              | Simple message logging     | Spans, structured data, context   |
| Implementation effort | Low                        | Medium-high                       |
| Immediate value       | High (broad compatibility) | Medium (fewer libraries)          |

Implement `log::Log` first for immediate ecosystem compatibility; a
`tracing::Layer` can follow, and `tracing-log` demonstrates they can coexist.

- tracing Layer/Subscriber:

  tracing is a powerful framework for instrumenting applications and libraries
  to collect structured, event-based diagnostic data, including spans with
  temporal context.

  femtologging now provides a `tracing_subscriber::Layer` implementation via
  `femtologging_rs::tracing_compat::layer()` and the concrete
  `FemtoTracingLayer` type. The layer mirrors the `log::Log` bridge's routing
  rules:

  - `tracing` targets are normalized from `::` to `.` before logger
    resolution.
  - Invalid targets fall back to the root logger instead of panicking.
  - Logger-level filtering still happens through `FemtoLogger::is_enabled_for`.
  - Converted records are dispatched through the existing queue-based
    handler path rather than a tracing-specific side channel.

  The first implementation is intentionally bounded to log-record semantics.
  `on_event` converts each tracing event into a `FemtoLogRecord`, storing
  structured fields in `RecordMetadata.key_values`. Supported field capture
  includes strings, booleans, signed and unsigned integers, floats, and a
  debug-rendered fallback for other values. Duplicate keys follow last-write
  wins semantics because the metadata carrier is a `BTreeMap<String, String>`.

  Span support is similarly bounded. `on_new_span` and `on_record` cache span
  fields in span extensions, and `on_event` merges the active span stack into
  the emitted record metadata under deterministic keys:

  - `span.0.name`, `span.0.<field>` for the outermost active span
  - `span.1.name`, `span.1.<field>` for the next nested span
  - and so on from root to current span

  This provides useful request and step context without claiming full tracing
  semantic export or distributed trace propagation.

  Capture is bounded while fields are visited rather than after the fact. The
  bridge reuses structured context's key-count, key-length, per-value and
  aggregate-byte limits (64 keys, 64-byte keys, 1,024-byte values and 16 KiB
  total) and adds a 16-span depth limit and a 16 KiB cap for an event message
  or its fallback rendering. Values are formatted through a byte-capped
  `fmt::Write` sink that stops a `Debug` implementation at the cap, preserves
  UTF-8 boundaries and places the `…` marker inside the limit; a complete short
  value that fits is retained even when the remaining room is smaller than the
  marker, and a field that cannot fit is omitted. Neither outcome rejects the
  record: final context admission still decides that, and a reserved key or
  oversized Rust scoped context can still reject a whole record and increment
  `get_context_dropped()`. Reserved event names are always retained, even when
  the budget is exhausted, so capture cannot bypass that rejection. Capture
  losses are reported separately through a rate-limited stderr warning whose
  count unit is a tracing capture (event, span creation, span update or event
  merge), not a record; event field capture and span merging are counted
  separately. If an application nests spans deeper than the depth limit,
  merging keeps the root-most spans so `span.0` remains the real root.

  The bridge also applies an explicit loop-prevention rule: targets that
  normalize to `femtologging` or start with `femtologging.` are ignored so
  femtologging's own internal diagnostics do not recurse back through the
  layer. An HTTP transport-origin rule complements it. An event emitted on an
  HTTP worker thread while that worker delivers a record is marked; every HTTP
  handler silently ignores marked records after its closed-handler check, while
  non-HTTP handlers still receive them. `on_event` captures the marker before
  field capture and suspends it for the rest of the call, so user code reached
  during dispatch emits application records rather than inheriting the
  transport origin. The marker is named `RecordOrigin::SelfDiagnostic` on the
  record, which describes the logger reporting on its own work instead of the
  adapter it came from, so the core record type stays free of transport terms.

  Suppression is deliberately unobservable through this library. The handler
  suppresses marked records and does not count them as drops: such a record is
  the logging system reporting on its own work, not a loss, and this handler
  exposes no outcome counters; bounded handler telemetry is a separate line of
  work. A maintainer who needs to see suppression raises the worker's `ureq`
  targets to DEBUG and watches a non-HTTP sink. The marker follows the worker
  thread rather than any target or level, so a record absent from the endpoint
  is evidence of suppression rather than an exact count: a filter or a failed
  delivery can also account for the absence.

  For Python-first hybrid applications, the package exposes
  `femtologging.setup_rust_tracing()` as an explicit convenience helper that
  installs
  `tracing_subscriber::registry().with(femtologging_rs::tracing_compat::layer())`
  as the process-global subscriber. This mirrors `setup_rust_logging()` in
  spirit while keeping the underlying Rust API composable for callers that want
  to add OpenTelemetry or other tracing layers themselves.

This focus on interoperability is strategically important. Rather than forcing
the entire ecosystem to adopt a new set of logging macros, `femtologging` can
gain traction by serving as a high-performance, robust backend for these
established interfaces.

### 6.5. Python standard-library handler adapter

`FemtoLogger` applies its logger-level threshold before dispatching records to
handlers. When a record reaches `StdlibHandlerAdapter`, the adapter constructs
a standard-library `LogRecord` and checks its mapped level against the wrapped
handler's current level before calling `Handler.handle()`. Records below the
handler threshold are discarded; accepted records are passed to the handler's
`handle()` method once. For handlers retaining the base
`logging.Handler.handle()` behaviour, normal execution evaluates the filter
chain once and, if it accepts, acquires the I/O lock and invokes `emit()`. A
subclass overriding `handle()` controls its own internal behaviour.

For screen readers: This sequence describes normal execution for a wrapped
handler retaining the base `logging.Handler.handle()` behaviour. FemtoLogger
sends a record to the adapter, which constructs a standard-library `LogRecord`
and compares its mapped level with the level value observed on the handler.
Lower records are discarded without calling `handle()`. The handler then
evaluates its filter chain once, which may short-circuit. If the chain accepts,
the handler acquires its I/O lock and invokes `emit()`; if the chain rejects or
a filter raises an exception, it does not acquire the lock or invoke `emit()`.
An `emit()` invocation does not guarantee successful output. Handler subclasses
overriding `handle()` define their own internal path.

```mermaid
sequenceDiagram
    participant Logger as FemtoLogger
    participant Adapter as StdlibHandlerAdapter
    participant Handler as logging.Handler
    participant Filter as logging.Filter

    Logger->>Adapter: handle_record(record)
    Adapter->>Adapter: _make_log_record(record)
    alt log_record.levelno >= handler.level
        Adapter->>Handler: handle(log_record)
        Handler->>Filter: filter(log_record)
        alt filter accepts
            Handler->>Handler: acquire lock and emit
        else filter rejects
            Handler-->>Adapter: no emission
        end
    else log_record.levelno < handler.level
        Adapter-->>Logger: discard without handle()
    end
```

**Figure: Wrapped standard-library handler level and filter dispatch.**

### 6.6. Message arguments and layout styles

[ADR 0012](adrs/adr-0012-message-interpolation-and-layout-styles.md) and the
[message interpolation design](message-interpolation-and-layout-design.md)
specify Python percent arguments, explicit brace message syntax, and separate
compiled brace record layouts. Caller-side message interpolation shipped in
roadmap task 3.5.1: `log`, the level methods, the exception wrapper, and the
module-level helpers accept positional arguments, a single mapping, non-string
messages, and a keyword-only `message_style`. Brace _record layouts_ are
accepted but not yet implemented (tasks 3.5.3–3.5.9); `message_style` changes
message syntax only.

Interpolation runs on the caller after level admission and before filters;
workers receive owned final text. This Python-specific contract qualifies the
macro-oriented lazy-evaluation discussion in §5.1: Python evaluates argument
expressions before the call, and later filter or queue rejection cannot undo
interpolation. Native Rust formatting semantics remain unchanged.

The dedicated design defines GIL attachment, lifetime and mutation semantics,
retained-data bounds, failure containment, filter/adapter views, configuration
migration, and measurable implementation acceptance criteria. Follow
[roadmap step 3.5](roadmap.md#35-message-arguments-and-independent-layout-styles)
for delivery sequencing.

## 7. Configuration and Runtime Control

Effective logging requires not only initial setup but also the ability to
control and modify logging behaviour at runtime.

### 7.1. Initial Setup: Levels, Handlers, Formatters

The initial configuration of `femtologging` will primarily be done
programmatically using the builder pattern described in section 6.3. This
involves:

- **Setting Global Log Levels:**

  - A compile-time maximum log level (e.g., via Cargo features like
    `max_level_info` or `release_max_level_warn`), which strips out log
    statements below this level at compilation.

  - A runtime global minimum log level, which acts as a default for all loggers
    unless overridden.

- **Instantiating and Configuring Handlers:** Defining instances of
  `FemtoFileHandler`, `FemtoSocketHandler`, etc., with their specific
  parameters (file paths, rotation settings, network addresses, ports). Each
  handler will spawn its own MPSC channel and consumer thread.

- **Assigning Formatters to Handlers:** Each handler will be associated with a
  `FemtoFormatter` instance (either a default or a custom one).

- **Adding Filters:** `FemtoFilter` instances can be associated with specific
  loggers (including the root logger) to provide granular control over log
  message processing. Per
  [ADR 0003](./adrs/adr-0003-python-stdlib-filter-parity.md), phased Python
  callback filter parity is targeted at logger and root filters; handler-level
  stdlib parity is explicitly deferred.

### 7.2. Dynamic Reconfiguration

A common operational requirement is the ability to change logging
configurations, especially log levels, without restarting the application.

- **The Challenge:** Modifying logging behaviour in a live, concurrent
  application requires careful synchronization to avoid inconsistencies or
  crashes.

- **Approaches in Rust for Dynamic Control:**

  - **Log Level Changes:** The effective log level for each logger can be stored
    in an `AtomicUsize` (or a similar atomic type representing the level).
    `FemtoLogger` instances (or the global dispatcher) would read this atomic
    value for each log call. Updates to the level can then be made atomically
    and safely from a control interface (e.g., a signal handler, a dedicated
    configuration thread, or an admin HTTP endpoint).

  - **Handler, Formatter, and Filter Changes:** These are more complex to manage
    dynamically. Modifying the set of active handlers, their formatters, or
    their filters typically involves:

    - Protecting the collection of active handler configurations with a
      concurrency primitive like `std::sync::RwLock`.

    - A mechanism to gracefully shut down consumer threads for removed or
      reconfigured handlers, ensuring any buffered messages are flushed.

    - A way to start new consumer threads for newly added handlers.

      The tracing-subscriber::reload::Handle offers a sophisticated model for
      this, allowing parts of a

      `tracing` subscriber (which could include filters or dispatch logic) to
      be swapped out at runtime. The `log4rs_dynamic_filters` crate also
      demonstrates dynamic control over filter parameters.

- `femtologging` **Strategy for Dynamic Reconfiguration:**
  - **Level changes remain atomic:** `FemtoLogger.set_level()` continues to use
    atomic storage for low-overhead level updates.

  - **Structured handler/filter mutation now uses a dedicated control plane:**
    runtime reconfiguration is exposed through `RuntimeConfigBuilder` and
    `LoggerMutationBuilder`, not through `LoggerConfigBuilder`. This keeps
    bootstrap semantics distinct from live mutation semantics.

  - **Collection updates are explicit:** handler and filter attachments support
    `unchanged`, `replace`, `append`, `remove`, and `clear` operations. This
    avoids the ambiguity of plain vectors, where an empty list cannot
    distinguish "clear the collection" from "leave it alone".

  - **Identity lives in the manager, not on the hot path:** the global manager
    retains shared handler/filter registries keyed by configuration ID together
    with per-logger attachment metadata. `FemtoLogger` continues to store only
    plain `Arc<dyn FemtoHandlerTrait>` and `Arc<dyn FemtoFilter>` collections
    so log dispatch and filter evaluation stay fast.

  - **Apply semantics are transactional at the library level:** newly declared
    handlers and filters are built before the live state is touched. The full
    post-mutation attachment graph is then computed and validated in memory
    before logger collections are swapped. Invalid IDs therefore fail without a
    partial runtime mutation.

  - **Scope remains intentionally narrow:** this phase covers Rust-backed
    handler and filter mutation plus optional `level` and `propagate` updates
    in the same transaction. Python callback filters, formatter hot-swapping,
    and richer stdlib parity stay in later roadmap items.

This design avoids a handler-specific `reconfigure()` trait requirement for the
current phase. Existing live handler `Arc`s are preserved for unchanged IDs,
while IDs explicitly replaced by the runtime builder are rebuilt and
re-attached. When a shared handler ID is replaced, every logger tracked by the
structured configuration metadata and still referencing that ID is refreshed to
point at the new shared runtime object.

Reloads that accept factory-bearing configuration remain inside the
trusted-code boundary: ``"()"`` filter entries stay trusted-code-equivalent and
are resolved and invoked again when a bootstrap-shaped reload enables factories
and reaches factory construction. See
[Filter factory trust boundary](users-guide.md#filter-factories-run-code) and
[Runtime reconfiguration](users-guide.md#change-configuration-at-runtime).

### 7.3. Integration with Application Configuration

If file-based configuration (e.g., YAML or TOML) is implemented in
`femtologging`, it should integrate smoothly with common application
configuration practices. This might involve:

- Reading a dedicated configuration file (e.g., `femtologging.yaml`).

- Allowing `femtologging` configuration to be a section within a larger
  application configuration file, which is then extracted and passed to
  `femtologging`'s initialization function.

- Potentially supporting environment variable overrides for certain
  configuration parameters.

Furthermore, if `femtologging` provides APIs for dynamic reconfiguration that
could be exposed via network endpoints (e.g., an HTTP endpoint to change log
levels, similar to ideas in or CPython's `logging.config.listen`), the
documentation must strongly emphasize the security implications. Such
endpoints, if not properly secured (e.g., via authentication, authorization,
network restrictions), could become a vector for attackers to disrupt logging
(e.g., by disabling critical security logs) or to cause denial-of-service
(e.g., by enabling excessively verbose logging to exhaust disk space or CPU).
While `femtologging` itself might not provide the HTTP server, its
reconfiguration API design should be mindful of these potential misuse
scenarios.

Configuration delivered through such an endpoint can also carry filter factory
entries (``"()"``), which are trusted-code-equivalent. A dotted target imports
modules during resolution and is then invoked; a direct callable object is
invoked without resolution. Endpoint validation must reject factory entries
before calling `dictConfig`, or use `allow_factories=False`. See
[Filter factory trust boundary](users-guide.md#filter-factories-run-code).

## 8. Key Recommendations and Future Directions

To guide the development of `femtologging`, a phased implementation roadmap, a
robust benchmarking strategy, and considerations for future enhancements are
proposed.

### 8.1. Suggested Implementation Roadmap

A phased approach will allow for iterative development and feedback:

- **Phase 1 (Core Functionality & Minimum Viable Product):**

  - Define `FemtoLogRecord` structure and core `FemtoLogger` logic (including
    logging macros and efficient level checking).

  - Implement the `FemtoFormatter` trait and a default string formatter.

  - Select and integrate an MPSC channel implementation (from Table 2).

  - Develop `FemtoStreamHandler` (for console output) and `FemtoFileHandler`,
    both utilizing the producer-consumer pattern with dedicated consumer
    threads.

  - Create the initial programmatic configuration API using the builder pattern.

  - Implement compile-time log level filtering via Cargo features.

  - Ensure fundamental `Send`/`Sync` safety throughout all components.

  - Establish basic unit and integration tests.

- **Phase 2 (Expanded Handlers & Core Features):**

  - Implement `FemtoRotatingFileHandler` and `FemtoTimedRotatingFileHandler`
    with their respective rotation logic managed by consumer threads.

  - Develop `FemtoSocketHandler`, including secure serialization (e.g., using
    `serde` with a format like MessagePack or CBOR) and reconnection logic.

  - Define the `FemtoFilter` trait and implement basic filter types (e.g.,
    level-based, string matching).

  - Implement dynamic log level updates at runtime (using atomic variables).

  - Provide compatibility with the `log` crate by implementing the `log::Log`
    trait.

  - Expand test coverage, including benchmarks.

- **Phase 3 (Advanced Features & Ecosystem Integration):**

  - Implement `FemtoHTTPHandler` for sending logs to web servers.

  - Develop a `tracing_subscriber::Layer` for integration with the `tracing`
    ecosystem, allowing `femtologging` handlers to process `tracing` events and
    spans.

  - Introduce file-based configuration (e.g., using YAML or TOML and `serde`).

  - Add phased Python stdlib filter parity for logger and root filters
    (callback filters plus `dictConfig` factory forms) in line with
    [ADR 0003](./adrs/adr-0003-python-stdlib-filter-parity.md).

  - Enhance structured logging capabilities in macros (e.g., more sophisticated
    value capture, easier context propagation).

  - Investigate and implement more sophisticated dynamic reconfiguration
    capabilities, allowing for the addition, removal, or modification of
    handlers and filters at runtime.

  - Explore performance optimizations like batching in consumer threads. See
    [ADR 0004](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md)
    for the analysis of batching strategies and the chosen drain-loop approach.

A strategic consideration for adoption is the "ecosystem play." While
`femtologging` will have its own powerful API, prioritizing integration with the
`log` crate (Phase 2) and `tracing` (Phase 3) could significantly accelerate
its uptake. This allows existing libraries and applications to benefit from
`femtologging`'s performance and handler architecture without needing to
rewrite their instrumentation calls. This path might be more impactful than
perfecting a unique file-based configuration format in the early stages.

It is also important to manage scope regarding feature parity with CPython's
`logging` module. CPython `logging` has a vast array of features, helper
classes, and niche handlers accumulated over many years (e.g.,
`BufferingFormatter`, `MemoryHandler`, `NTEventLogHandler`, specific filter
types, adapter classes, `namer`/`rotator` callables for `BaseRotatingHandler`).

`picologging` itself acknowledges limitations and may not implement every
obscure feature.

`femtologging` should focus on the 80/20 rule: implement the most commonly used
and impactful handlers and features that align well with Rust's idioms.
Decisions to include more niche CPython features should be driven by clear
demand and suitability for the Rust ecosystem, rather than a goal of absolute,
one-to-one parity.

### 8.2. Benchmarking Approach

A rigorous benchmarking strategy is essential to validate `femtologging`'s
performance goals and compare it against alternatives.

- **Targets for Comparison:**

  - CPython `logging` (standard library, as a baseline).

  - `picologging` (the primary inspiration, for direct performance comparison
    where feasible).

  - Popular Rust logging libraries:

    - `log` crate with `env_logger` or `simple_logger`.

    - `slog`.

    - `tracing` with a basic `tracing_subscriber::fmt` layer.

- **Key Benchmarking Scenarios:**

  - **Throughput:** Maximum number of log messages processed per second. This
    should be tested with varying numbers of producer threads, different log
    message complexities (e.g., simple strings vs. messages with multiple
    arguments and structured data), and different active handlers.

  - **Latency:**

    - Hot path latency: Time taken from the logging macro call until the
      `FemtoLogRecord` is successfully enqueued into the MPSC channel.

    - End-to-end latency: Time from the logging macro call until the message is
      written to its final destination by the consumer thread (harder to
      measure accurately but indicative of overall performance).

  - **Overhead of Disabled Logs:** Measure the performance impact (ideally
    near-zero) of log statements that are filtered out by compile-time level
    settings and runtime level settings.

  - **Handler-Specific Performance:** Benchmark individual handlers (e.g.,
    `FemtoFileHandler`, `FemtoSocketHandler`) under load to identify
    bottlenecks in formatting or I/O.

  - **Memory Usage:** Track memory consumption under various logging loads.

  - Utilize benchmark scenarios similar to those published for `picologging` to
    allow for more direct comparisons where the underlying operations are
    analogous. Tools like `criterion.rs` should be used for robust benchmarking
    in Rust.

The first concrete step towards this plan now lives in
`rust_extension/benches/config.rs`. The suite constructs an `Arc`-sharing
configuration via `ConfigBuilder` and records three metrics: direct
`build_and_init` calls, Python's `basicConfig`, and the `dictConfig` pipeline
fed with a builder-generated schema. This keeps the builder as the canonical
surface while providing measurable data points for both the Rust and Python
entry points.

Complementary compatibility tests ensure those code paths remain in lock-step.
`rust_extension/src/config/config_tests.rs` gained `rstest` coverage proving
that `with_default_level` applies identically to the root logger and its
descendants, and `tests/features/config_compat.feature` (plus
`tests/test_config_compat.py`) now drives snapshot-tested `pytest-bdd`
scenarios covering both the builder↔`dictConfig` round-trip and parity between
builder output and `basicConfig`. Together, these additions close the loop on
the roadmap item to expand tests and introduce benchmarking for the
configuration system.

### 8.3. Exploring Advanced Asynchronous Capabilities

While the initial handler implementations will use dedicated OS threads for
their consumer logic (which is a robust and simple model), future versions of
`femtologging` could explore deeper integration with Rust's `async`/`await`
ecosystem. This is particularly relevant for applications already built around
an async runtime like Tokio or `async-std`.

Python `log_context(**fields)` stores a copied mapping in a `ContextVar`.
Python logging methods and module-level functions copy the active task-local
fields into record metadata when they create a record, before queueing it. A
new asyncio task inherits a snapshot of the Python context at task creation;
subsequent changes remain local to each task. Nested Python scopes override
same-named fields from outer scopes.

Rust scoped context remains an OS-thread-local stack. `LogContextGuard` is
`!Send` and `!Sync`, records its owner thread and unique frame identity, and
removes only its own frame when dropped on that thread. Keep it in a
thread-affine synchronous scope, rather than across an `await` that may resume
on another thread. Rust macros and the Rust `log` and `tracing` bridges merge
the active Rust context when creating a record. Explicit Rust key-values and
tracing event or span fields take precedence over same-named scoped fields.

Python and Rust contexts do not transfer implicitly. Python entrypoints use
Python task-local fields only; Rust macros and bridges use Rust thread-local
fields only. Code crossing that boundary must pass the required metadata
explicitly. Once merged, record metadata is owned by the record and remains
unchanged when queued to consumer threads.

- **Async MPSC Channels:** Utilize MPSC channel implementations that are
  designed for async contexts, such as `tokio::sync::mpsc`, `flume`'s async
  variants, or `async-channel`.

- Async Consumer Tasks: Implement handler consumer logic as async tasks that can
  be spawned onto a shared async runtime. This could potentially lead to more
  efficient resource utilization in heavily async applications compared to
  dedicating an OS thread per handler.

  Crates like async-log and

  `async_logger_log` are already exploring this space, providing patterns for
  asynchronous logging. Adopting such capabilities would make

  `femtologging` a more natural fit for the growing number of async-first Rust
  projects.

### 8.4. Enhancing Structured Logging Features

While the initial macros will support basic key-value pair logging, there's
scope for more advanced structured logging features:

- **Deeper Key-Value Integration:** More sophisticated ways to capture and
  represent structured data, perhaps with type information preserved more
  explicitly if not pre-formatted to strings.

- **Direct** `serde::Serialize`**:** For values that are
  `Send + serde::Serialize`, allow them to be captured directly and serialized
  by the `FemtoFormatter` or a specialized network handler. This would enable
  richer, typed structured logs.

- **Schema Compatibility:** Design formatters or provide adapters to produce log
  output compatible with common structured logging schemas and platforms, such
  as the OpenTelemetry Log Data Model, ELK (Elasticsearch, Logstash, Kibana)
  stack ingestion formats, or JSON structures suitable for Datadog, Splunk,
  etc. The `tracing-opentelemetry` crate provides a good example of integrating
  with such ecosystems.

### 8.5. Packaging and release process

The Python package is built with maturin from the repository root and the Rust
extension in `rust_extension/`. The extension crate is `publish = false` and is
shipped inside the Python distribution. Release builds select the explicit
`python` feature and exclude `test-util`. The Cargo defaults remain unchanged:

```toml
default = ["extension-module", "python", "log-compat", "tracing-compat"]
```

`test-util` is a separate, non-default feature. Coverage uses
`.github/uv-test-util.toml` through `UV_CONFIG_FILE`, while development and
heavy tests opt in to `python,test-util`. The release wheel probe verifies that
no test hook appears in the installed production wheel's native module, the
`FemtoLogger` type, the package namespace, or the shipped stub. The
fresh-failure hooks are gated behind `python,test-util` like the timed-rotation
hooks. The address-returning `*_ptrs_for_test` methods are replaced by opaque
`AttachmentIdentity` tokens that compare with `Weak::ptr_eq`; the token class
is not registered with the Python module and never exposes an address.

The release workflow builds one sdist and native, per-interpreter wheels for
CPython 3.12, 3.13 and 3.14 on Linux x86_64/aarch64, macOS x86_64/arm64, and
Windows x86_64. It does not build ABI3, Python 3.15, free-threaded, or Windows
arm64 wheels. Pull-request CI runs the reusable build and verifies that exactly
one sdist is present, then installs a native wheel and a rebuilt sdist.

On a version tag, the workflow checks the tag against both package manifests,
attests all wheels and the sdist, and publishes them to PyPI using Trusted
Publishing. It creates or reuses a draft GitHub Release and publishes it only
after reconciling its assets with PyPI. Existing bytes are canonical in this
order: PyPI, GitHub Release, then the current build. Only missing filenames are
uploaded, and matching SHA-256 digests are required before the draft is
published. Re-running a tag therefore succeeds without replacing assets.

The workflow's release decision and known limits are recorded in
[ADR-0008](./adrs/adr-0008-release-pipeline.md). Telemetry steps were not
adopted.

## 9. Conclusion

The proposed design for `femtologging` outlines a path towards a
high-performance, robust, and safe logging framework for Rust. By drawing
inspiration from `picologging`'s performance achievements and systematically
leveraging Rust's unique strengths, `femtologging` aims to offer a compelling
alternative for demanding applications.

### 9.1. Summary of `femtologging`'s Strengths

The core strengths of the proposed `femtologging` design are:

- **Compile-Time Safety:** Rust's ownership and type system will be used to
  prevent common bugs and ensure memory safety without runtime overhead.

- **Pervasive Multithreading:** The universal application of the
  producer-consumer pattern for all handlers decouples logging I/O from
  application threads, enhancing performance and resilience.

- **High Performance:** Achieved through efficient hot paths, lazy evaluation,
  optimized formatting, careful MPSC channel selection, and compile-time
  optimizations.

- **Familiar yet Idiomatic API:** Combining conceptual familiarity from
  CPython's `logging` with Rust's idiomatic practices (traits, macros, error
  handling) aims for a good developer experience.

- **Extensibility:** Trait-based design for handlers, formatters, and filters
  will allow users to customize and extend the library.

The success of `femtologging` will ultimately be measured by its ability to
deliver on these strengths. Key metrics will include raw performance benchmarks
against both Python logging solutions and other Rust logging libraries, the
ease with which developers (especially those familiar with Python's `logging`)
can adopt and use the library, its stability and reliability in highly
concurrent applications, and its reception within the Rust community,
particularly if developed as an open-source project. The proposed design
positions `femtologging` favourably against these potential metrics by
prioritizing performance, safety, and a considered approach to API design and
ecosystem integration.

### 9.2. Alignment with User Requirements

The design directly addresses the primary requirements set forth:

- **Rebuild of** `picologging` **in Rust:** `femtologging` takes `picologging`'s
  performance-oriented philosophy as a starting point and re-architects it for
  the Rust environment.

- **Emphasis on Compile-Time Safety:** This is a foundational principle, guiding
  the entire design to leverage Rust's safety guarantees and avoid `unsafe`
  code.

- **Pervasive Multithreading:** The producer-consumer model is mandated for all
  handler types, ensuring consistent multithreaded operation.

- **Pervasive Use of Producer-Consumer for CPython Stdlib Handler Types:** The
  design explicitly maps common CPython `logging.handlers` to `femtologging`
  equivalents, each operating within the producer-consumer paradigm.

- **Adoption from picologging:** The producer-consumer model changes what an
  adopter can assume about a returned log call, the lifetime of a queued
  record, and the shutdown an application owes. The
  [picologging migration guide](picologging-migration-guide.md) explains those
  operational differences alongside the API differences, so an adopter can
  inventory affected calls, translate handlers and configuration, and shut down
  without mistaking a queued record for a delivered one. See
  [§6.1](#61-balancing-api-familiarity-with-rust-idioms) for the scope of that
  guidance.

### 9.3. Call to Action/Next Steps

This design proposal provides a strong and detailed foundation for the
development of `femtologging`. The next logical step is to commence with Phase
1 of the suggested implementation roadmap. This initial phase will focus on
establishing the core components, implementing essential handlers, and creating
the foundational programmatic API, thereby delivering a minimum viable product
that can be tested, benchmarked, and iterated upon. Subsequent phases will
build upon this core to expand handler variety, enhance features, and deepen
integration with the broader Rust ecosystem.
