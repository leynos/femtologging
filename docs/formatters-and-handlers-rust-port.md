# Porting Formatters and Handlers to Rust

This document outlines a safe and thread‑aware design for moving formatting and
handler components from Python to Rust. It complements the
[roadmap](./roadmap.md) and expands on the design ideas described in <!--
markdownlint-disable-next-line MD013 -->
[`rust-multithreaded-logging-framework-for-python-design.md`](./rust-multithreaded-logging-framework-for-python-design.md).

## Goals

- Provide Rust implementations of formatting and handler logic equivalent to
  CPython's `logging` module, keeping API familiarity.
- Ensure all components satisfy `Send`/`Sync`, so they can operate across
  threads without unsafe code.
- Maintain a producer–consumer model for handlers, so application threads are
  never blocked by I/O.
- Introduce a `FemtoLevel` enum, so loggers can efficiently filter messages
  before records reach handlers.
- Use `crossbeam-channel` as the initial MPSC queue, consistent with
  [`dependency-analysis.md`](./dependency-analysis.md).

`FemtoLogRecord` bundles these fields into a `RecordMetadata` struct. The
struct contains timestamp, source location, thread data and structured
key‑value pairs. Formatters read this metadata to produce fully detailed
messages.

## FemtoFormatter Trait

`FemtoFormatter` defines how a `FemtoLogRecord` becomes a string. The default
implementation is intentionally simple and follows a common "logger [LEVEL]
message" convention:

```rust
pub trait FemtoFormatter: Send + Sync {
    fn format(&self, record: &FemtoLogRecord) -> String;
}

pub struct DefaultFormatter;

impl FemtoFormatter for DefaultFormatter {
    fn format(&self, record: &FemtoLogRecord) -> String {
        let message = escape_message_line_separators(record.message());
        let mut output = format!("{} [{}] {}", record.logger(), record.level_str(), message);
        // Stack and exception payloads follow on new lines, unescaped.
        output
    }
}
```

Formatters are `Send + Sync` so a handler thread can hold them without
synchronization. Custom formatters may store additional configuration, such as
timestamp layouts. Future extensions can include structured output with `serde`
when network handlers are introduced.

> **Update (2026-11-22):** `DefaultFormatter` now escapes the ten
> `str.splitlines()` separators in the message field, using
> `char::escape_debug`,
> so message text cannot start a line that looks like another record. Stack and
> exception payloads, and every other formatter path, still receive the raw
> text; see
> [Default formatter message framing](developers-guide.md#default-formatter-message-framing).

## FemtoHandler Trait and Implementations

Each handler owns an MPSC receiver and runs in a dedicated consumer thread.
Application code holds the sender cloned from the channel. Handlers implement a
common trait:

```rust
pub trait FemtoHandlerTrait: Send + Sync {
    fn handle(&self, record: FemtoLogRecord) -> Result<(), HandlerError>;
    fn flush(&self) -> bool { true }
    fn flush_until(&self, _context: &FlushContext) -> bool { false }
}

/// Base Python-exposed class. Methods are no-ops by default.
#[pyclass(name = "FemtoHandler", subclass)]
pub struct FemtoHandler;
```

The default deliberately fails closed without calling the synchronous `flush()`
method. A custom handler that needs to participate in
`FemtoLogger::flush_handlers()` must override `flush_until(context)` and honour
the context's deadline itself; synchronous arbitrary handler code cannot be
preempted by the logger.

User-defined Python handlers are the exception. For them the barrier calls the
handler's callable `flush`, treating a missing or non-callable `flush` as an
opt-out that is confirmed once the record reaches the handler, a `None` or
truthy return as success, and a raise or any other falsy return as failure. The
call runs synchronously on the worker, so the deadline bounds the wait for the
answer rather than the duration of the handler's own flush.

Implementations respect the configured overflow policy when forwarding a record
to the worker queue. `Drop` uses `try_send`, immediately returning
`Err(HandlerError::QueueFull)` when the queue is full and
`Err(HandlerError::Closed)` if the worker has shut down. `Block` performs a
blocking `send`, which either succeeds or yields `Err(HandlerError::Closed)` if
the channel is disconnected. `Timeout` waits for the configured duration using
`send_timeout`, returning `Err(HandlerError::Timeout(duration))` when the wait
expires or `Err(HandlerError::Closed)` if the worker stops. All of these errors
propagate across the FFI boundary as `PyRuntimeError`, allowing Python callers
to decide whether to retry or fall back.

Advanced use cases can specify an overflow policy when constructing a handler.
Python callers pass an overflow policy string literal ("drop", "block", or
"timeout:N") to the constructor, where N is the timeout in milliseconds (for
example, "timeout:500"). The policy may also be extended to support options
like back pressure, writing overflowed messages to a separate file, or emitting
metrics for monitoring purposes:

- **Drop** – current default; records are discarded when the queue is full.
- **Block** – the call blocks until space becomes available.
- **Timeout** – wait for a fixed duration before giving up and dropping the
  record.

Every handler provides a `flush()` method, so callers can force pending
messages to be written before shutdown.

```python
import pytest
from femtologging import FemtoFileHandler

# Block until space is available
handler = FemtoFileHandler(
    "app.log",
    capacity=4096,
    flush_interval=1,
    policy="block",
)

# Or wait up to 250 ms when the queue is full
timeout_handler = FemtoFileHandler(
    "app.log",
    capacity=4096,
    flush_interval=10,
    policy="timeout:250",
)

# Drop raises when the queue is full
drop_handler = FemtoFileHandler(
    "app.log",
    capacity=1,
    flush_interval=1,
    policy="drop",
)
drop_handler.handle("core", "INFO", "first")
with pytest.raises(RuntimeError) as err:
    drop_handler.handle("core", "INFO", "second")
assert str(err.value) == "queue is full"
```

Legacy constructors have been removed:

- ``with_capacity``
- ``with_capacity_blocking``
- ``with_capacity_timeout``
- ``with_capacity_flush``
- ``with_capacity_flush_blocking``
- ``with_capacity_flush_timeout``
- ``with_capacity_flush_policy``

The timeout behaviour is configured via the policy string as ``"timeout:N"``,
where ``N`` is the timeout in milliseconds and must be greater than zero.

Customize capacity, flush behaviour or overflow policy via keyword arguments to
the constructor.

The constructor enforces several invariants on the configuration:

- ``capacity`` and ``flush_interval`` must be greater than zero.
- ``policy`` must be ``"drop"``, ``"block"`` or ``"timeout:N"``.
- ``N`` must be greater than zero when specifying a timeout policy.

### StreamHandler

`FemtoStreamHandler` writes formatted records to `stdout` or `stderr`. The
consumer thread receives `FemtoLogRecord` values, moves the writer and
formatter into the worker thread, and writes directly without locking. This
mirrors the design in
[`concurrency-models-in-high-performance-logging.md`][ cmhp-log]. The default
bounded queue size is 1024 records, but `FemtoStreamHandler::with_capacity`
lets callers configure a custom capacity when needed. Flushing is driven by a
timeout measured in milliseconds.

Dropping a handler closes its channel and waits briefly for the worker to
finish flushing. If the worker does not signal completion within the configured
flush timeout (one second by default), a warning is printed, and the drop
continues, preventing deadlocks during shutdown. The closer does not join the
worker: joining would also wait for thread-local destructors, which user code
can make block, so the thread is detached and reclaimed by the operating system
when it exits. The completion signal is raised after the worker body ends and
its writer and formatter are dropped, so it marks the end of the worker body,
not the delivery of every record: a record dropped because the queue was full,
or a write that failed, still leaves the signal raised. The worker logs flush
I/O errors without propagating them, and a panic can bypass the final flush
altogether. A closer whose wait times out observes neither the signal nor the
worker's state, and may return while the worker is still writing; `close()`
returns no status by which to tell the cases apart. The signal does not mark
the thread's exit: thread-local destructors run after the worker body returns,
so the thread may outlive the closer.

#### Sequence Diagram

```mermaid
sequenceDiagram
    participant Caller
    participant FemtoStreamHandler
    participant Channel
    participant WorkerThread
    participant Stream

    Caller->>FemtoStreamHandler: handle(FemtoLogRecord)
    FemtoStreamHandler->>Channel: try_send(record)
    Note right of Channel: (Non-blocking, async)
    WorkerThread-->>Channel: receive(record)
    WorkerThread->>Stream: format + write(record)
    WorkerThread->>Stream: flush()
```

### FileHandler

`FemtoFileHandler` behaves similarly but manages an owned file handle. Rotation
variants (`FemtoRotatingFileHandler`, `FemtoTimedRotatingFileHandler`) build on
this by performing rotation logic inside their consumer threads.

The Rust implementation resides under `rust_extension/src/handlers/file`. This
module is split into three pieces, so each concern stays focused:

1. `config.rs` — configuration structures and defaults.
2. `worker.rs` — the background writer thread and its helper types.
3. `mod.rs` — the public `FemtoFileHandler` API.

```rust
use femtologging_rs::handlers::file::FemtoFileHandler;
```

`FemtoFileHandler` exposes `flush()` and `close()` methods, so callers can
drain pending records and stop the background thread explicitly. Dropping the
handler still performs this cleanup if the methods aren't invoked.

By default, the file handler flushes the underlying file after every record to
maximize durability. To batch writes, pass a custom configuration via
`FemtoFileHandler::with_capacity_flush_policy()` (Rust) or set keyword
arguments on ``FemtoFileHandler`` (Python). Setting ``flush_interval`` defers
flushing until the specified number of records have been written. The value
must be greater than zero, so periodic flushing always occurs. Higher values
reduce syscall overhead in high-volume scenarios. Internally, the handler
buffers writes with `BufWriter`, so records only reach the file once a flush
occurs or the handler shuts down.

The worker thread begins processing records as soon as the handler is created.
Production code therefore leaves the optional `start_barrier` field unset. Unit
tests may use this barrier to synchronize multiple workers, avoiding race
conditions. Should a future feature require coordinated startup (for example,
rotating several files at once), the `WorkerConfig` creation logic will need to
expose this.

Calling `flush()` sends a `Flush` command to the worker thread and then waits
on a dedicated acknowledgement channel for confirmation. The worker responds
after flushing its writer, giving the caller a deterministic way to ensure all
pending records are persisted. The wait is bounded by the handler's
`flush_timeout_secs` setting (one second by default) to avoid indefinite
blocking.

All handlers spawn their consumer threads on creation and expose a
`snd: Sender<FemtoLogRecord>` to the logger. The logger clones this sender when
created, ensuring log messages are dispatched without blocking. Dropping the
sender signals the consumer to finish once the queue is drained.

#### RotatingFileHandler

`FemtoRotatingFileHandler` mirrors Python's `RotatingFileHandler` and rotates
when the log file exceeds a configured `max_bytes`.

The implementation is split by concern in
`rust_extension/src/handlers/rotating/`: `core.rs` contains the pure Rust
`FemtoRotatingFileHandler` and `RotationConfig` logic, `python.rs` contains
`HandlerOptions` plus the `PyRotatingFileHandler` wrapper (`#[pyclass]` name
`"FemtoRotatingFileHandler"`), and `mod.rs` wires feature-gated exports.

By default, `max_bytes` and `backup_count` are `0`. A `max_bytes` of `0`
disables rotation entirely. A `backup_count` of `0` retains no history, so a
rollover truncates the base file and stops. These defaults are consistent
across the Rust builder and Python API.

- The worker thread evaluates rotation without blocking producers using the
  formatted record length. Let `tracked_bytes` be the number of bytes the
  worker has written since the last rollover (including bytes currently
  buffered in `BufWriter`), and let `next_record_bytes` be the length of the
  formatted record. Rotation occurs when:
  `tracked_bytes + next_record_bytes > max_bytes`. This avoids flush-dependent
  drift and does not require forcing a flush before the check.
- If `next_record_bytes` alone exceeds `max_bytes`, the worker triggers an
  immediate rollover whenever rotation is enabled. After the cascade it
  truncates the base file and writes the oversized record to the freshly
  truncated base file in full, mirroring CPython so no record is split across
  files.
- Rotation closes the active file handle, then renames existing files from
  highest to lowest index (``<path>.<n>`` → ``<path>.<n+1>``, …, ``<path>`` →
  ``<path>.1``), and finally opens a fresh base file. The cascade deletes any
  file whose new index would exceed `backup_count`, so only the configured
  number of backups remain. Closing the handle first is required on Windows.
  The implementation swaps the live `BufWriter` onto an append handle long
  enough to drop the original descriptor before the rename sequence begins. If
  reopening the fresh file fails the worker keeps writing through the append
  handle, and tests can force this path by calling the
  `_force_rotating_fresh_failure_for_test` hook, which toggles a thread-safe
  failure flag exposed via the Python bindings.
- Filename indices start at `1` and increase sequentially up to
  `backup_count`; rollover prunes any files numbered above that cap.
- `max_bytes` and `backup_count` are surfaced through the Rust builder and
  Python API to keep configuration familiar.

Unit tests exercise the rotation predicate, the rename cascade, and the
behaviour of the `FemtoRotatingFileHandler` when wired through the worker
thread. Behavioural tests in Python verify size-based rotation, backup pruning,
and multi-backup cascades via syrupy snapshots. Additional worker-focused tests
assert that rotation runs on the consumer thread and that producers remain
non-blocking even if rotation work is artificially stalled.

## Thread Safety Considerations

- `FemtoLogRecord` and any user data it carries must implement `Send` so records
  can cross threads. Non‑`Send` values should be formatted into strings on the
  producer side.
- Handler state (stream, file, formatter) is encapsulated inside the consumer
  thread. Only the `Sender` is shared with producer threads, eliminating the
  need for additional locks.
- The default bounded capacity of 1024 records from
  [`dependency-analysis.md`](./dependency-analysis.md) prevents unbounded
  memory usage if a consumer stalls.
- No `unsafe` blocks are necessary; all concurrency primitives come from `std`
  or `crossbeam-channel`.

## Testing

Rust unit tests use the `rstest` crate, as shown in
[`rust-testing-with-rstest-fixtures.md`][rstest-fixtures]. Handlers should
expose minimal hooks (e.g. returning formatted strings in test mode) so tests
can verify output without relying on external I/O. Integration tests will
instantiate loggers and handlers together to ensure proper channel operation
and thread termination.

## Next Steps

1. Implement the `FemtoFormatter` trait and `DefaultFormatter` in Rust.
2. Port `StreamHandler` and `FileHandler` following the producer–consumer model.
3. Update the roadmap once these components have stable tests.
4. Expand with rotating and network handlers as described in the roadmap's later
   phases.

[cmhp-log]:
./concurrency-models-in-high-performance-logging.md#1-the-picologging-concurrency-model-a-hybrid-approach

[rstest-fixtures]: ./rust-testing-with-rstest-fixtures.md
