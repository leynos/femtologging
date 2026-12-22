# Femtologging Configuration Design Document

## 1. Core Configuration Model: The Builder Pattern

The primary and recommended method for configuring `femtologging` in new
applications will be a fluent builder API. This pattern promotes clarity, type
safety (especially in Rust), and discoverability. The legacy, logging-style
helpers (`basicConfig`, `dictConfig`) are retained for backwards compatibility,
but each translates its inputs into builder invocations so the builder API
remains the canonical source of configuration truth.

### 1.1. Rust Builder API Design

The Rust configuration will expose a `ConfigBuilder` struct, allowing for a
programmatic and type-safe setup of the logging system.

```rust
// Public concrete enum accepted by `ConfigBuilder::with_handler`.
pub enum HandlerBuilder {
    Stream(StreamHandlerBuilder),
    File(FileHandlerBuilder),
    Rotating(RotatingFileHandlerBuilder),
    TimedRotating(TimedRotatingFileHandlerBuilder),
    Socket(SocketHandlerBuilder),
    Http(HTTPHandlerBuilder),
}

pub enum FormatterId {
    Default,
    Custom(String),
}

pub struct ConfigBuilder {
    // Internal state to hold configuration parts
    version: u8,
    disable_existing_loggers: bool,
    default_level: Option<FemtoLevel>,
    formatters: BTreeMap<String, FormatterBuilder>,
    filters: BTreeMap<String, FilterBuilder>, // see §1.1.1 "Filters" (<#111-filters>)
    handlers: BTreeMap<String, HandlerBuilder>,
    // `HandlerBuilder` is a concrete enum; later insertions with the same ID
    // overwrite earlier ones.
    loggers: BTreeMap<String, LoggerConfigBuilder>,
    root_logger: Option<LoggerConfigBuilder>,
}

impl ConfigBuilder {
    /// Creates a new, empty `ConfigBuilder`.
    pub fn new() -> Self { /* ... */ }

    /// Sets the configuration schema version. Currently, only 1 is supported.
    pub fn with_version(mut self, version: u8) -> Self { /* ... */ }

    /// Sets whether existing loggers should be disabled upon configuration.
    pub fn with_disable_existing_loggers(mut self, disable: bool) -> Self { /* ... */ }

    /// Sets the default log level for loggers that do not have an explicit level configured.
    pub fn with_default_level(mut self, level: FemtoLevel) -> Self { /* ... */ }

    /// Adds a formatter configuration by its unique ID, replacing any existing entry.
    pub fn with_formatter(mut self, id: impl Into<String>, builder: FormatterBuilder) -> Self {
        /* ... */
    }

    /// Adds a filter configuration by its unique ID, replacing any existing entry.
    pub fn with_filter(mut self, id: impl Into<String>, builder: FilterBuilder) -> Self {
        /* ... */
    }

    /// Adds a handler configuration by its unique ID.
    pub fn with_handler<B>(mut self, id: impl Into<String>, builder: B) -> Self
    where
        B: Into<HandlerBuilder>,
    {
        self.handlers.insert(id.into(), builder.into());
        self
    }

    /// Adds a logger configuration by its name, replacing any existing entry.
    pub fn with_logger(
        mut self,
        name: impl Into<String>,
        builder: LoggerConfigBuilder,
    ) -> Self {
        /* ... */
    }

    /// Sets the configuration for the root logger. Calling this multiple times
    /// replaces the previous root logger.
    pub fn with_root_logger(
        mut self,
        builder: LoggerConfigBuilder,
    ) -> Self {
        /* ... */
    }

    /// Finalizes the configuration and initializes the global logging system.
    pub fn build_and_init(self) -> Result<(), ConfigError> { /* ... */ }
}

// In femtologging::config::LoggerConfigBuilder
pub struct LoggerConfigBuilder {
    level: Option<FemtoLevel>,
    propagate: Option<bool>,
    filters: Vec<String>,
    handlers: Vec<String>,
}

impl LoggerConfigBuilder {
    /// Creates a new `LoggerConfigBuilder`.
    pub fn new() -> Self { /* ... */ }

    /// Sets the log level for this logger.
    pub fn with_level(mut self, level: FemtoLevel) -> Self { /* ... */ }

    /// Sets whether messages should propagate to parent loggers.
    pub fn with_propagate(mut self, propagate: bool) -> Self { /* ... */ }

    /// Sets the filter identifiers, replacing any previously configured filters.
    pub fn with_filters<I, S>(mut self, filter_ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        /* ... */
    }

    /// Sets the handler identifiers, replacing any previously configured handlers.
    pub fn with_handlers<I, S>(mut self, handler_ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        /* ... */
    }
}

// In femtologging::config::FormatterBuilder
pub struct FormatterBuilder {
    format: Option<String>,
    datefmt: Option<String>,
    // style: Option<FormatterStyle>, // Future: For %, {, $ styles
}

impl FormatterBuilder {
    /// Creates a new `FormatterBuilder`.
    pub fn new() -> Self { /* ... */ }

    /// Sets the format string for the formatter.
    pub fn with_format(mut self, format_str: impl Into<String>) -> Self { /* ... */ }

    /// Sets the date format string for the formatter.
    pub fn with_datefmt(mut self, date_format_str: impl Into<String>) -> Self { /* ... */ }
}

// In femtologging::handlers::HandlerBuilderTrait (and specific builders)
pub trait HandlerBuilderTrait: Send + Sync {
    type Handler: FemtoHandlerTrait;

    fn build_inner(&self) -> Result<Self::Handler, HandlerBuildError>;

    fn build(&self) -> Result<Box<dyn FemtoHandlerTrait>, HandlerBuildError> {
        let handler = self.build_inner()?;
        Ok(Box::new(handler))
    }
}

// Builders capture any required context directly. The earlier
// `build_handler(&ConfigContext)` design has been dropped; shared state is
// injected through builder fields instead of a dedicated context object.
//
// Built handlers are wrapped in `Arc<dyn FemtoHandlerTrait>` during realization.
// The same `Arc` is attached to multiple loggers, enabling safe cross-thread
// sharing of a single handler instance.

// Example: In femtologging::handlers::FileHandlerBuilder
pub struct FileHandlerBuilder {
    path: String,
    mode: Option<String>,
    encoding: Option<String>,
    level: Option<FemtoLevel>,
    formatter: Option<FormatterConfig>,
    filters: Vec<String>,
    capacity: Option<usize>,
    flush_after_records: Option<NonZeroU64>, // records
}

impl FileHandlerBuilder {
    /// Creates a new `FileHandlerBuilder` for a given path.
    pub fn new(path: impl Into<String>) -> Self { /* ... */ }

    /// Sets the file opening mode (e.g., "a", "w").
    pub fn mode(mut self, mode: impl Into<String>) -> Self { /* ... */ }

    /// Sets the encoding for the file.
    pub fn encoding(mut self, encoding: impl Into<String>) -> Self { /* ... */ }

    /// Sets the log level for this handler.
    pub fn with_level(mut self, level: FemtoLevel) -> Self { /* ... */ }

    /// Sets the formatter for this handler.
    ///
    /// Accepts either a registered formatter identifier (`FormatterId::Default`
    /// or `FormatterId::Custom`) or a concrete [`FemtoFormatter`] instance.
    /// Supplying an instance allows bespoke formatting without touching
    /// global registries.
    pub fn with_formatter<F>(mut self, formatter: F) -> Self
    where
        F: IntoFormatterConfig,
    { /* ... */ }

    /// Sets the filter identifiers, replacing any previously configured filters.
    pub fn with_filters<I, S>(mut self, filter_ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        /* ... */
    }

    /// Sets the internal channel capacity for the handler.
    pub fn with_capacity(mut self, capacity: usize) -> Self { /* ... */ }

    /// Sets how often the worker thread flushes the file. Measured in
    /// records and must be greater than zero so periodic flushing always
    /// occurs.
    pub fn with_flush_after_records(mut self, interval: NonZeroU64) -> Self { /* ... */ }
}

impl HandlerBuilderTrait for FileHandlerBuilder { /* ... */ }


// Example: In femtologging::handlers::StreamHandlerBuilder
pub struct StreamHandlerBuilder {
    stream_target: String, // "stdout", "stderr", or "ext://sys.stdout", "ext://sys.stderr"
    level: Option<FemtoLevel>,
    formatter: Option<FormatterConfig>,
    filters: Vec<String>,
    capacity: Option<usize>,
    flush_after_ms: Option<NonZeroU64>, // milliseconds
}

impl StreamHandlerBuilder {
    /// Creates a new `StreamHandlerBuilder` writing to stdout.
    pub fn stdout() -> Self { /* ... */ }

    /// Creates a new `StreamHandlerBuilder` writing to stderr.
    pub fn stderr() -> Self { /* ... */ }

    /// Sets the target stream (e.g., "stdout", "stderr").
    pub fn stream_target(mut self, target: impl Into<String>) -> Self { /* ... */ }

    /// Sets the log level for this handler.
    pub fn with_level(mut self, level: FemtoLevel) -> Self { /* ... */ }

    /// Sets the formatter for this handler.
    ///
    /// Identifiers remain supported for backwards compatibility, but callers
    /// can hand in formatter instances (or Python callables through the
    /// bindings) to customize output dynamically.
    pub fn with_formatter<F>(mut self, formatter: F) -> Self
    where
        F: IntoFormatterConfig,
    { /* ... */ }

    /// Sets the filter identifiers, replacing any previously configured filters.
    pub fn with_filters<I, S>(mut self, filter_ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        /* ... */
    }

    /// Sets the internal channel capacity for the handler.
    pub fn with_capacity(mut self, capacity: usize) -> Self { /* ... */ }

    /// Sets the flush timeout in milliseconds. Must be greater than zero.
    pub fn with_flush_after_ms(mut self, timeout_ms: NonZeroU64) -> Self { /* ... */ }
}

impl HandlerBuilderTrait for StreamHandlerBuilder { /* ... */ }

```

The file builder uses `flush_after_records` measured in records, while the
stream builder's `flush_after_ms` is a duration in milliseconds. These
semantics intentionally differ: file handlers flush after a set number of
records, whereas stream handlers flush after a period of inactivity. Their
dictionary representations mirror these names to avoid ambiguity.

Both builders now accept `NonZeroU64` in Rust, enforcing the non-zero
constraint at the type level. Python receives `u64` and validates inputs,
raising `ValueError` for zero values and `OverflowError` for negative values or
values exceeding the unsigned 64-bit range. This type unification (Issue #168)
and method rename (Issue #238) ensure consistent error handling and a unified
`with_flush_after_*` naming pattern while preserving the distinct flush
semantics described above.

#### 1.1.1 Filters

Filters implement the `FemtoFilter` trait and decide whether a `FemtoLogRecord`
is processed.

The current implementation recognizes two concrete Rust-backed filter builders:

- `LevelFilterBuilder` admits records at or above `min_level`, at or below
  `max_level`, or within both bounds inclusively. Building fails when neither
  bound is set, or when `min_level` is more severe than `max_level`. This acts
  after any per-logger level gating.
- `NameFilterBuilder` admits records whose logger name starts with a given
  prefix. Filters are registered via `ConfigBuilder.with_filter()` and
  referenced by loggers through `LoggerConfigBuilder.with_filters()`.

`ConfigBuilder` currently extracts known filter builders in order, so adding a
new Rust builder variant requires updating this extraction logic.

Filters run only after the logger has accepted the record based on its level.
Records failing the logger's level check are dropped before any filter runs, so
filters merely further narrow which records proceed to handlers. A logger
filter runs only on the logger receiving the logging call: it does not cascade
to descendants or records propagated from descendants, matching CPython. Attach
a filter to a handler with `with_filters(...)` for application-wide enrichment.
Handler filters run on the producer thread for every record routed to that
handler, including propagated records. Reconfiguring a logger replaces its
filter set: `apply_logger_config` clears any existing filters only after all
filter IDs validate, replacing them with the newly specified set.

ADR 0003 defines the accepted direction for Python standard library parity:
logger and root filters will also support Python callback filters
(`logging.Filter` objects or callables), evaluated on the producer path with
record enrichment persisted into Rust-owned metadata before queueing.[^adr003]
The ADR also defines the callback-enrichment persistence contract:

- Enrichment keys must be strings and must not collide with stdlib
  `LogRecord` attributes or femtologging-reserved metadata keys. One
  case-sensitive reserved-name predicate governs Python `extra`, scoped
  context, Rust `push_log_context`, callback enrichment, and HTTP
  serialization. Admission validates key length, reserved name, key count,
  value length, and aggregate size in that order; HTTP serialization
  defensively omits reserved names from `key_values` so records constructed
  without admission cannot override authoritative fields.
- Enrichment values may only be `str`, `int`, `float`, `bool`, or `None`.
  Non-string scalar values are stringified before persistence.
- Enrichment is bounded to 64 keys per record, 64 UTF-8 bytes per key, 1,024
  UTF-8 bytes per value, and 16 KiB total serialized enrichment payload per
  record.

Macro-driven structured logging and scoped context propagation use the same
producer-side bounds and reserved-name predicate when materializing
`RecordMetadata.key_values`. Inline macro fields override scoped-context values
on key collisions before the merged map is validated and persisted. Reserved
names fail the merged validation, so Rust `log_with_metadata` drops the record
and increments its context-drop counter rather than admitting an overriding
field.

### 1.2. Python Builder API Design (Congruent with Rust and Python Schemas)

The Python API will mirror the Rust builder's semantics, providing a familiar
and idiomatic Python interface. This will involve exposing builder classes and
methods via `PyO3` bindings. Type hints will be used for clarity.

`FilterBuilder` refers to the filter types described in §1.1.1
[Filters](#111-filters). The module currently exposes two constructors:

- `LevelFilterBuilder()`, configured with `with_min_level(level)` and/or
  `with_max_level(level)`.
- `NameFilterBuilder(prefix: str)`.

ADR 0003 extends this API direction by adding Python callback filter parity for
logger and root filters in a phased rollout.[^adr003]

String level parameters accept case-insensitive names: `TRACE`, `DEBUG`, `INFO`,
`WARN`, `WARNING`, `ERROR`, and `CRITICAL`. `WARN` and `WARNING` are
equivalent. `NOTSET` is not supported.

```python
# In femtologging.config
from typing import List, Optional, Union
from .levels import FemtoLevel  # Enum of logging levels


class ConfigBuilder:
    def __init__(self) -> None: ...
    def with_version(self, version: int) -> "ConfigBuilder": ...
    def with_disable_existing_loggers(self, disable: bool) -> "ConfigBuilder": ...
    def with_default_level(self, level: Union[str, FemtoLevel]) -> "ConfigBuilder":
        ...
        # accepts "TRACE", "DEBUG", "INFO", "WARN", "WARNING", "ERROR", "CRITICAL"

    def with_formatter(
        self, id: str, builder: "FormatterBuilder"
    ) -> "ConfigBuilder": ...  # replaces existing formatter
    def with_filter(
        self, id: str, builder: "FilterBuilder"
    ) -> "ConfigBuilder": ...  # replaces existing filter
    def with_handler(
        self,
        id: str,
        builder: Union[
            "FileHandlerBuilder",
            "RotatingFileHandlerBuilder",
            "TimedRotatingFileHandlerBuilder",
            "StreamHandlerBuilder",
            "SocketHandlerBuilder",
            "HTTPHandlerBuilder",
        ],
    ) -> "ConfigBuilder": ...
    def with_logger(
        self, name: str, builder: "LoggerConfigBuilder"
    ) -> "ConfigBuilder": ...  # replaces existing logger
    def with_root_logger(
        self, builder: "LoggerConfigBuilder"
    ) -> "ConfigBuilder": ...  # replaces previous root logger
    def build_and_init(self) -> None: ...


class LoggerConfigBuilder:
    def __init__(self) -> None: ...
    def with_level(self, level: Union[str, FemtoLevel]) -> "LoggerConfigBuilder":
        ...
        # accepts "TRACE", "DEBUG", "INFO", "WARN", "WARNING", "ERROR", "CRITICAL"

    def with_propagate(self, propagate: bool) -> "LoggerConfigBuilder": ...
    def with_filters(
        self, filter_ids: List[str]
    ) -> "LoggerConfigBuilder": ...  # replaces existing filters
    def with_handlers(
        self, handler_ids: List[str]
    ) -> "LoggerConfigBuilder": ...  # replaces existing handlers


class FormatterBuilder:
    def __init__(self) -> None: ...
    def with_format(self, format_str: str) -> "FormatterBuilder": ...
    def with_datefmt(self, date_format_str: str) -> "FormatterBuilder": ...

    # def style(self, style: str) -> "FormatterBuilder": ... # Future


# In femtologging.handlers
class HandlerBuilder:  # Abstract base class or conceptual union
    # Common methods
    def with_level(self, level: Union[str, FemtoLevel]) -> "HandlerBuilder":
        ...
        # accepts "TRACE", "DEBUG", "INFO", "WARN", "WARNING", "ERROR", "CRITICAL"

    def with_formatter(
        self,
        formatter: str
        | collections.abc.Callable[[collections.abc.Mapping[str, object]], str],
    ) -> "HandlerBuilder": ...
    def with_filters(
        self, filter_ids: List[str]
    ) -> "HandlerBuilder": ...  # replaces existing filters
    def with_capacity(
        self, capacity: int
    ) -> "HandlerBuilder": ...  # Common for queue-based handlers


class FileHandlerBuilder(HandlerBuilder):
    def __init__(self, path: str) -> None: ...
    def mode(self, mode: str) -> "FileHandlerBuilder": ...
    def encoding(self, encoding: str) -> "FileHandlerBuilder": ...
    def with_flush_after_records(self, interval: int) -> "FileHandlerBuilder": ...


class StreamHandlerBuilder(HandlerBuilder):
    @classmethod
    def stdout(cls) -> "StreamHandlerBuilder": ...
    @classmethod
    def stderr(cls) -> "StreamHandlerBuilder": ...
    def stream_target(
        self, target: str
    ) -> (
        "StreamHandlerBuilder"
    ): ...  # "stdout", "stderr", "ext://sys.stdout", "ext://sys.stderr"
    def with_flush_after_ms(self, flush_ms: int) -> "StreamHandlerBuilder": ...


# New
class BackoffConfig:
    def __init__(self, config: dict[str, int] | None = None) -> None: ...


class SocketHandlerBuilder(HandlerBuilder):
    def __init__(self) -> None: ...
    def with_tcp(self, host: str, port: int) -> "SocketHandlerBuilder": ...
    def with_unix_path(self, path: str) -> "SocketHandlerBuilder": ...
    def with_connect_timeout_ms(self, timeout: int) -> "SocketHandlerBuilder": ...
    def with_write_timeout_ms(self, timeout: int) -> "SocketHandlerBuilder": ...
    def with_max_frame_size(self, size: int) -> "SocketHandlerBuilder": ...
    def with_tls(
        self,
        domain: str | None = None,
        *,
        insecure: bool = False,
    ) -> "SocketHandlerBuilder": ...
    def with_backoff(self, config: BackoffConfig) -> "SocketHandlerBuilder": ...


class HTTPHandlerBuilder(HandlerBuilder):
    def __init__(self) -> None: ...
    def with_endpoint(self, url: str, method: str = "POST") -> "HTTPHandlerBuilder": ...
    def with_filters(self, filter_ids: List[str]) -> "HTTPHandlerBuilder": ...
```

### 1.3. Implemented handler builders

The implementation provides `FileHandlerBuilder`, `RotatingFileHandlerBuilder`,
`TimedRotatingFileHandlerBuilder`, `StreamHandlerBuilder`,
`SocketHandlerBuilder`, and `HTTPHandlerBuilder` over the existing handler
types. `HTTPHandlerBuilder` is available from the Rust API; `ConfigBuilder`
stores it in its public `Http` variant. `FileHandlerBuilder` supports capacity
and flush interval, `RotatingFileHandlerBuilder` layers on `max_bytes` and
`backup_count` rotation thresholds, and `TimedRotatingFileHandlerBuilder`
layers on `when`, `interval`, `backup_count`, `utc`, and `at_time`. Rotation is
opt-in for the size-based builder: `max_bytes` and `backup_count` must be
supplied together. When both thresholds are omitted, the handler stores
`(0, 0)`, which disables rotation entirely. A mismatched pair, where one value
is zero and the other is non-zero, raises a `ValueError` through the validation
path in `rust_extension/src/handlers/rotating/python.rs`, so invalid rollover
settings fail fast. Invalid integer bounds are rejected by the typed
conversion-and-validation path before the builder is created, rather than
relying on a blanket PyO3 `OverflowError` for all bad inputs. The timed
rotation builder validates its inputs eagerly: unsupported `when` values, zero
`interval`, and `at_time` on cadences that do not use a time-of-day trigger all
raise `ValueError`, while supplying negative or out-of-range integers for
`interval` is rejected during typed conversion. Unlike size-based rotation,
`backup_count == 0` does not disable timed rotation; it retains all timestamped
backups indefinitely. The `StreamHandlerBuilder` configures the stream target
and capacity. All builders expose `build()` methods returning ready‑to‑use
handlers. Advanced options such as file encoding or custom writers are deferred
until the corresponding handler features are ported from picologging. The Rust
implementation stores the configured thresholds on `FemtoRotatingFileHandler`
so later work can wire in the rotation algorithm without changing the builder
API. Internally, a shared `FileLikeBuilderState` keeps the queue configuration
logic in one place for both file-based builders, reducing duplication and
ensuring validation stays consistent.

`SocketHandlerBuilder` follows the same fluent approach but focuses on
transport concerns rather than file metadata. Callers select either a TCP
endpoint (IPv4 or IPv6) or a Unix domain socket path, with the builder
enforcing mutual exclusion so `dictConfig` mistakes fail fast. Separate connect
and write timeouts mirror the runtime split between establishing the connection
and flushing frames. TLS configuration exposes the SNI domain and an `insecure`
switch for test environments, while optional backoff parameters (base, cap,
reset-after, deadline) tune the reconnection strategy. The `as_dict()` helper
surfaced through PyO3 keeps snapshot tests deterministic and documents the
resolved configuration.

`RotatingFileHandlerBuilder` accepts formatter callables, a direct
`FormatterBuilder`, or a named formatter registered through `ConfigBuilder`.
Named formatter IDs resolve while `build_and_init()` constructs the handler.

#### Overflow policy options

Both file-derived builders expose a `with_overflow_policy` fluent that applies
back-pressure rules to the worker queue. Callers pass the helper class
`OverflowPolicy`, using its factory methods to create strongly typed policies.
`OverflowPolicy.drop()` and `OverflowPolicy.block()` need no parameters, while
`OverflowPolicy.timeout(ms)` validates that `ms` is positive before returning
the bounded-wait variant. The fluent stores the resolved `OverflowPolicy` to
keep subsequent calls and the Rust build pipeline aligned. Direct construction
uses `HandlerOptions.policy`, which accepts the string forms parsed by
`file::parse_overflow_policy`: `"drop"`, `"block"`, or `"timeout:N"` with a
positive integer suffix. A bare `"timeout"` still raises the targeted guidance
error emitted by the parser.

To keep the Python surface ergonomic, `FemtoRotatingFileHandler` accepts an
optional `HandlerOptions` instance bundling queue capacity, flush interval,
overflow policy, and rotation thresholds. The constructor mirrors the builder
fluents so direct construction honours the same validation rules:

- `capacity` defaults to `DEFAULT_CHANNEL_CAPACITY` and must be greater than
  zero. It feeds `with_capacity` on the file builders and the underlying queue
  limits on the Rust side.
- `flush_interval` defaults to `1`. Positive values are validated by
  `file::validate_params`, while passing `-1` normalizes to the default
  interval to preserve the "flush on every record" behaviour without repeating
  the constant.
- `policy` defaults to `"drop"`. The field accepts exactly `"drop"`,
  `"block"`, or `"timeout:N"` (with positive integer `N`). The string feeds
  `file::parse_overflow_policy`, so providing `"timeout"` without a suffix
  still surfaces the explicit guidance about the required numeric value.
- `rotation` is an optional `(max_bytes, backup_count)` tuple. When provided,
  both values must be positive or construction fails with
  `ROTATION_VALIDATION_MSG`. Omitting it or passing `(0, 0)` disables rotation,
  matching the builder defaults.
- `max_bytes` and `backup_count` are writable attributes storing the validated
  thresholds. They default to zero so rotation stays disabled until explicitly
  configured and track any updates performed after instantiation.

The options object therefore aligns the handler constructor with the builder
surface whilst still allowing rotation to be configured in a single argument or
adjusted after creation when tests need to manipulate individual thresholds.

#### Internal batch capacity is not queue capacity

The workers that drain file and stream handler queues have a second bound that
is not part of the public configuration surface: the number of commands one
drain collects before dispatching them. It lives in
`rust_extension/src/handlers/batching.rs` as `BatchConfig`, defaults to 64, and
is shared by both workers. It is deliberately separate from `capacity`:

- `capacity` is the bounded queue between callers and the worker. It governs
  backpressure and overflow, so a full queue makes `handle` drop, block, or
  time out according to the overflow policy.
- The batch bound limits only how many already-queued commands one wake-up
  gathers. Exceeding it is never an error and never drops a record; the worker
  simply returns for the remainder on its next pass.

Neither the Rust builders nor the Python surface exposes a batch setting. Tests
and benchmarks that need a different bound use the test-only seams
(`TestConfig.batch` for the file handler and `StreamHandlerConfig::with_batch`
for the stream handler), both gated behind `test-util`. Ordinary formatted
segments are separately bounded to 64 records and 256 KiB so a large configured
drain cannot become an unbounded allocation. A single formatted record larger
than 256 KiB is still supported: an empty segment always accepts it and submits
it alone, so peak formatted storage is one full segment plus the record being
formatted.

### 1.4. Class diagram

The relationships among the builder types and the `dictConfig` helper are
summarized below:

```mermaid
classDiagram
    class ConfigBuilder {
        +with_version(version)
        +with_disable_existing_loggers(flag)
        +with_formatter(id, builder)
        +with_filter(id, builder)
        +with_handler(id, builder)
        +with_logger(name, builder)
        +with_root_logger(builder)
        +build_and_init()
    }
    class FormatterBuilder {
        +with_format(fmt)
        +with_datefmt(datefmt)
    }
    class FileHandlerBuilder {
        +__init__(path)
        +with_formatter(formatter)
    }
    class RotatingFileHandlerBuilder {
        +__init__(path)
        +with_formatter(formatter)
        +with_max_bytes(max_bytes)
        +with_backup_count(count)
    }
    class TimedRotatingFileHandlerBuilder {
        +__init__(path)
        +with_formatter(formatter)
        +with_when(when)
        +with_interval(interval)
        +with_backup_count(count)
        +with_utc(utc)
        +with_at_time(at_time)
    }
    class StreamHandlerBuilder {
        +stdout()
        +stderr()
        +with_formatter(formatter)
    }
    class SocketHandlerBuilder {
        +__init__()
        +with_tcp(host, port)
        +with_unix_path(path)
        +with_connect_timeout_ms(timeout)
        +with_write_timeout_ms(timeout)
        +with_max_frame_size(size)
        +with_tls(domain, insecure)
        +with_backoff(config)
        +with_formatter(formatter)
    }
    class HTTPHandlerBuilder {
        +with_endpoint(url, method)
        +with_filters(filter_ids)
    }
    class FilterBuilder {
        +build()
    }
    class LoggerConfigBuilder {
        +with_level(level)
        +with_filters(filters)
        +with_handlers(handlers)
        +with_propagate(flag)
    }
    class FileLikeBuilderState {
        +capacity
        +flush_interval
        +overflow_policy
        +formatter
    }
    class dictConfig {
        +dictConfig(config)
    }
    dictConfig --> ConfigBuilder
    ConfigBuilder --> FormatterBuilder
    ConfigBuilder --> FileHandlerBuilder
    ConfigBuilder --> StreamHandlerBuilder
    ConfigBuilder --> SocketHandlerBuilder
    ConfigBuilder --> HTTPHandlerBuilder
    ConfigBuilder --> FilterBuilder
    ConfigBuilder --> LoggerConfigBuilder
    FileHandlerBuilder *-- FileLikeBuilderState
    RotatingFileHandlerBuilder *-- FileLikeBuilderState
    TimedRotatingFileHandlerBuilder *-- FileLikeBuilderState
    ConfigBuilder --> RotatingFileHandlerBuilder
    ConfigBuilder --> TimedRotatingFileHandlerBuilder
    LoggerConfigBuilder --> FileHandlerBuilder
    LoggerConfigBuilder --> StreamHandlerBuilder
    LoggerConfigBuilder --> SocketHandlerBuilder
    LoggerConfigBuilder --> HTTPHandlerBuilder
    FileHandlerBuilder --> FormatterBuilder
    StreamHandlerBuilder --> FormatterBuilder
    SocketHandlerBuilder --> FormatterBuilder
    LoggerConfigBuilder --> FilterBuilder
    LoggerConfigBuilder --> "uses" FormatterBuilder
    LoggerConfigBuilder --> "references" FileHandlerBuilder
    LoggerConfigBuilder --> "references" StreamHandlerBuilder
    LoggerConfigBuilder --> "references" SocketHandlerBuilder
    FileHandlerBuilder --> "uses" FormatterBuilder
    StreamHandlerBuilder --> "uses" FormatterBuilder
    SocketHandlerBuilder --> "uses" FormatterBuilder
```

**Figure 1.4:** Builder relationships and configuration flow.

### 1.5. Interaction sequences

The configuration flow and runtime log path are illustrated below to show how
Python builders cooperate with the Rust filter map and how filters gate records
before handlers run.

```mermaid
sequenceDiagram
  autonumber
  actor PyApp as Python App
  participant PyCB as Py ConfigBuilder
  participant RsCB as Rust ConfigBuilder
  participant FReg as Filter Registry
  participant Ld as LoggerConfigBuilder
  participant LG as FemtoLogger

  PyApp->>PyCB: with_filter("only_info", LevelFilterBuilder(...))
  PyCB->>RsCB: with_filter(id, builder)
  PyApp->>PyCB: add_logger(... filter_ids=["only_info"])
  PyApp->>PyCB: build_and_init()
  PyCB->>RsCB: build_and_init()
  RsCB->>FReg: build FilterBuilders -> Arc<dyn FemtoFilter>
  FReg-->>RsCB: built_filters map
  RsCB->>Ld: apply_logger_config(filter_ids, built_filters)
  Ld->>LG: create logger and attach filters
  RsCB-->>PyCB: initialized
  PyCB-->>PyApp: ready
```

```mermaid
sequenceDiagram
  autonumber
  participant App as Caller
  participant LG as FemtoLogger
  participant FS as Filters
  participant HD as Handlers

  App->>LG: log(record)
  LG->>FS: for each filter: should_log(record)?
  alt any filter denies
    FS-->>LG: denied
    LG-->>App: suppressed (None)
  else all allow
    FS-->>LG: allowed
    LG->>HD: dispatch(record)
    HD-->>LG: handled
    LG-->>App: handled (Some)
  end
```

## 2. Backwards Compatibility APIs

`femtologging` will provide functions in the Python package to ensure backwards
compatibility with existing codebases that use standard `logging` configuration
methods. These functions will internally leverage the new builder API.

### 2.1. `basicConfig`

The `femtologging.basicConfig(**kwargs)` function offers a subset of the
standard `logging.basicConfig` interface.

- **Functionality:** It configures the root logger with a single handler and
  optional level.

- **Internal Translation:**

  - `level`, `filename`, `stream`, `handlers`, `force`, `format`, and
    `datefmt` are supported. `format` and `datefmt` configure the handler this
    function builds: an empty `format` selects message-only output, and
    `datefmt` without `format` selects the standard library's
    `%(levelname)s:%(name)s:%(message)s` layout. `filemode`, `style`,
    `encoding`, and `errors` are not supported, and combining `format` or
    `datefmt` with `handlers` raises `ValueError` because a caller-supplied
    handler already owns its layout.

  - The function instantiates a `ConfigBuilder` when no pre-constructed
    `handlers` are supplied.

  - If `filename` is provided, a `FileHandlerBuilder` targets the given path.
    Otherwise, a `StreamHandlerBuilder` writes to `stderr` by default or to
    `stdout` when `stream` is `sys.stdout`.

  - The handler is registered under a default identifier and attached to the
    root logger. The root's level is set if `level` is provided.

  - Passing `force=True` uses the `FemtoLogger.clear_handlers` method to
    remove any existing root handlers before applying the new configuration.

  - Python argument validation runs before the root logger changes, so an
    argument-validation failure leaves existing handlers in place. The
    guarantee does not extend to later handler-construction failures: with
    `force=True`, existing handlers are cleared before the replacement handler
    is built.

  - `ConfigBuilder.build_and_init()` finalizes the setup.

The interaction sequence is illustrated below:

```mermaid
sequenceDiagram
    actor User
    participant basicConfig
    participant FemtoLogger
    participant ConfigBuilder
    participant HandlerBuilder
    participant FormatterBuilder
    User->>basicConfig: Call basicConfig(level, filename, stream, force, handlers, format, datefmt)
    alt force is True
        basicConfig->>FemtoLogger: clear_handlers()
    end
    alt handlers provided
        basicConfig->>FemtoLogger: add_handler(h) for each handler
    else filename or stream provided
        basicConfig->>ConfigBuilder: instantiate
        alt filename
            ConfigBuilder->>HandlerBuilder: FileHandlerBuilder(filename)
        else stream
            ConfigBuilder->>HandlerBuilder: StreamHandlerBuilder(stream)
        end
        alt format or datefmt
            basicConfig->>FormatterBuilder: select layout and date format
            FormatterBuilder-->>basicConfig: formatter
            basicConfig->>HandlerBuilder: with_formatter(formatter)
        end
        ConfigBuilder->>FemtoLogger: with_root_logger(logger_cfg)
        ConfigBuilder->>ConfigBuilder: build_and_init()
    end
    basicConfig->>FemtoLogger: set_level(level)
```

### 2.2. `dictConfig`

`femtologging.dictConfig(config: dict)` translates the standard
`logging.config.dictConfig` schema into builder calls. The function processes
components in a fixed order to honour dependencies:

1. The `version` key must be `1`; any other value raises `ValueError`.
2. `disable_existing_loggers` is mapped directly to
   `ConfigBuilder.with_disable_existing_loggers`.
3. **Formatters** are created first. Each entry yields a `FormatterBuilder`
   populated via `with_format` and `with_datefmt`.
4. **Filters** are resolved next. Each entry in the top-level `filters`
   section is built before any logger or root configuration references it.
   Declarative `{"level": ...}` and `{"name": ...}` entries are built directly,
   while stdlib factory entries `{"()": "path.to.Factory", ...}` are resolved
   in Python during this phase and instantiated with the remaining keys as
   keyword arguments.
5. **Handlers** follow. Supported string class names are resolved via an
   internal registry of builder classes:
   - `"logging.StreamHandler"` and `"femtologging.StreamHandler"`
     → `StreamHandlerBuilder`
   - `"logging.FileHandler"` and `"femtologging.FileHandler"`
     → `FileHandlerBuilder`
   - `"logging.handlers.RotatingFileHandler"`,
     `"logging.RotatingFileHandler"`, `"femtologging.RotatingFileHandler"`,
     and `"femtologging.FemtoRotatingFileHandler"` →
     `RotatingFileHandlerBuilder`
   - `"logging.handlers.TimedRotatingFileHandler"`,
     `"logging.TimedRotatingFileHandler"`,
     `"femtologging.TimedRotatingFileHandler"`, and
     `"femtologging.FemtoTimedRotatingFileHandler"` →
     `TimedRotatingFileHandlerBuilder`
   - `args` and `kwargs` may be provided either as native structures or as
     strings, which are safely evaluated with `ast.literal_eval`.
   - For stream handlers, `ext://sys.stdout` and `ext://sys.stderr` are
     accepted targets.
   - Unsupported handler classes in any handler class mapping raise a
     `ValueError`.
   - Handler `level` settings are unsupported and produce `ValueError`.
     Handler `filters` values are string lists resolved against the top-level
     filter registry.
6. **Loggers** are processed next. Each definition yields a
   `LoggerConfigBuilder` with optional `level`, `handlers`, `filters`, and
   `propagate` settings. Logger and root `filters` values are lists of filter
   identifiers that reference entries declared in the top-level `filters`
   section, so those identifiers must already have been resolved during the
   filters phase.
7. Finally, the **root** logger configuration is applied.

In the shipped implementation, top-level ``filters`` entries support both the
declarative ``{"level": ...}`` / ``{"name": ...}`` forms and the stdlib factory
form ``{"()": "path.to.FilterFactory", ...}``.[^adr003] Factory entries are
resolved in Python during the filters phase, instantiated with the remaining
keys as keyword arguments, and wrapped as producer-thread callback filters. The
callback may be either a plain callable or a ``logging.Filter``-style object
exposing ``filter(record)``.

Factory entries are trusted-code-equivalent input. A dotted string target is
imported and resolved, then invoked; a direct callable object skips resolution
but is still invoked. Callers that accept lower-trust configuration must reject
factory entries or call ``dictConfig(config, allow_factories=False)``, which
rejects any top-level filter entry carrying a ``"()"`` key, by presence alone,
before resolution or invocation. That check does not scan nested values. An
allowlist applied after resolution or invocation is too late. See the
[filter factory trust boundary](users-guide.md#filter-factories-run-code).

When a Python callback filter accepts a record, any new or modified attributes
it adds to the mutable ``logging.LogRecord`` view are copied into
``RecordMetadata.key_values`` before the record crosses the async queue
boundary. Accepted enrichment keys must be non-empty strings that do not
collide with stdlib ``LogRecord`` attributes or femtologging-reserved keys. A
callback that changes a reserved attribute is ignored with a warning, and the
original attribute value is restored. Values are limited to ``str``, ``int``,
``float``, ``bool``, and ``None`` and are stringified into Rust-owned metadata
with bounds of 64 keys, 64 UTF-8 bytes per key, 1,024 UTF-8 bytes per value,
and 16 KiB total per record.

The declared filters phase is a preflight, not only a loop. With
`allow_factories=False`, every entry in the `filters` section is checked for a
``"()"`` key and accepted entries are snapshotted before any builder exists, so
a mapping that mutates between reads cannot introduce a factory later. With
factories enabled, each entry is read as it is constructed, which keeps the
standard library's loop semantics for a trusted factory that adjusts a later
entry. The module split behind this behaviour and the internal
`build_filter_from_dict(..., allow_factories=...)` contract are recorded in the
[developers guide](developers-guide.md#configuration-module-layout).

The ADR defines the conflict rules for mixed declarative and factory syntax:

- If a filter entry uses `"()"`, it is treated as a factory entry and must not
  include `level` or `name`.
- If a filter entry omits `"()"`, it must include exactly one of `level` or
  `name`.
- Mixed or ambiguous forms are rejected with `ValueError`. No precedence is
  applied between factory and declarative keys.

`incremental=True` is explicitly rejected. The implementation favours explicit
errors for malformed structures, unknown handler classes, or other unsupported
features to aid debugging.

### 2.3. `fileConfig`

`femtologging.fileConfig(fname: str, **kwargs)` supports INI-style
configuration files, as per `logging.config.fileConfig`.

- **Functionality:** This method reads configuration from a file in a format
  compatible with Python's `ConfigParser`.

- **Internal Translation:**

  - **Rust-backed INI Parsing:** The `fileConfig` function (in Python)
    delegates INI parsing to `parse_ini_file` in the Rust extension. The helper
    uses the `rust-ini` crate to read the file with optional encoding support
    and returns an ordered list of `(section, entries)` pairs, so Python can
    preserve insertion order when translating the configuration.

  - **Bounded, Type-Checked Source Reads:** The helper opens the source once,
    read-only, and inspects the opened handle's file type rather than the
    path, so a replacement between a separate check and the read cannot swap
    in a different kind of file. Only regular files are read; symlinks that
    resolve to regular files are followed, while directories, devices such
    as `/dev/zero`, FIFOs, and sockets are rejected with `OSError` before any
    bytes are consumed. The read is capped at an inclusive 1 MiB
    (1,048,576-byte) budget with `take(limit + 1)`, and excess input raises
    `RuntimeError` before decoding or parsing. The budget is enforced during
    the read rather than taken from metadata: a special source can report an
    arbitrary size, and a continuously readable source never reaches EOF.
    The buffer is reserved once at the budget plus one byte, so vector growth
    cannot double it past that bound, and the helper never reads or retains
    more than one byte past the budget, whatever the source claims. Opening a
    FIFO with no writer can still block in `open(2)`; that liveness concern is
    outside this change, which targets memory exhaustion (CWE-400), and a
    nonblocking open would require a new platform-specific dependency.

  - **Python-side Conversion to** `dictConfig` **Schema:** The Rust-parsed data
    is returned to Python. The Python `fileConfig` function converts this
    INI-style data into a dictionary structure that strictly adheres to the
    `dictConfig` schema. This conversion involves:

    - Identifying `[loggers]`, `[handlers]`, `[formatters]` sections and their
      `keys` attributes.

    - For each component (logger, handler, formatter), extracting its specific
      configuration from sections like `[logger_<name>]`, `[handler_<name>]`,
      `[formatter_<name>]`.

    - **Parameter Evaluation:** Handler `args` and `kwargs` values are left as
      strings but pass through placeholder substitution using values from the
      `[DEFAULT]` section and the `defaults` argument. The expanded values are
      later safely evaluated by `dictConfig` using `ast.literal_eval`, keeping
      evaluation consistent across both configuration flows. Other handler
      options and logger values are not expanded.

    - The `defaults` dictionary passed to `fileConfig()` will be used to
      substitute `%(key)s` placeholders in handler `args` and `kwargs`
      values. Other handler options and logger values are not expanded.

    - **Linear Placeholder Scanning:** Placeholder matching is a forward-only
      scan rather than a backtracking regular expression. For each position,
      the scanner finds the earliest `%(` opener and the first `)` after it; a
      candidate is a placeholder only when its name is non-empty and the
      closer is followed by `s`. A failed candidate is abandoned at its own
      closer, so malformed input is scanned once. This avoids the quadratic
      suffix rescanning that an unanchored `%\(([^)]+)\)s` search performed on
      text containing many unterminated openers.

    - **Raw Parameter Size Limit:** A handler's raw `args` or `kwargs` value
      is rejected with `ValueError` when it exceeds 65,536 Unicode code
      points. The check runs before expansion, so the placeholder scan is
      bounded by the raw option text.

    - **Cumulative Expansion Limit:** One budget of 1,048,576 Unicode code
      points spans every handler `args` value (including the implicit `"()"`
      default) and every present `kwargs` value in one `fileConfig` call. The
      expander checks the budget before copying each literal segment and each
      replacement, and it assembles a field only after that field fits the
      budget remaining. An over-budget field raises `ValueError` naming the
      handler and field without echoing configuration values, and the call
      applies no configuration.

  - **Delegation to** `dictConfig`**:** Finally, the fully formed
    `dictConfig`-compatible dictionary is passed to
    `femtologging.dictConfig()`. This makes `fileConfig` a two-stage process:
    INI parsing (Rust) -> `dictConfig` dictionary conversion (Python) ->
    builder realization. The approach keeps the builder API as the canonical
    configuration surface and ensures `dictConfig` validation logic remains the
    single source of truth.

The shipped implementation intentionally mirrors `dictConfig`'s restrictions:
filters and formatters remain unsupported, handler-level overrides trigger
`ValueError`, and formatter sections reject `class`, `defaults`, or `style`.
Placeholder expansion is scoped to handler parameters so formatter strings such
as `%(message)s` remain untouched. These constraints keep `fileConfig`
predictable today while leaving space for future relaxations when the builder
surfaces mature further.

## 3. Runtime Reconfiguration

Configuration that carries filter factory entries (``"()"``) remains
trusted-code-equivalent during reconfiguration: every bootstrap-shaped reload
that enables factories and reaches factory construction resolves and invokes
those factories again. Use ``allow_factories=False`` for lower-trust reloads,
which rejects the entries before any of them runs; see the
[filter factory trust boundary](users-guide.md#filter-factories-run-code) and
[runtime reconfiguration](users-guide.md#change-configuration-at-runtime).

### 3.1. Bootstrap transaction boundary

`ConfigBuilder::build_and_init()` is split into a fallible preparation step and
a commit whose own fallible work is finished before the first mutation.
Preparation validates the whole configuration and assembles a
`PreparedConfiguration`; the commit then applies it in one transition. The
split is what makes the operation atomic from the caller's perspective.

Preparation runs in this order:

1. The schema version and root logger are checked.
2. Every configured logger name is validated, before any handler is
   constructed. A malformed name therefore fails before a file destination is
   opened as a side effect of handler construction.
3. The handler and filter registries are built.
4. Each logger plan is resolved: handler and filter identifiers are looked up,
   unknown and duplicate identifiers are rejected, and Python-backed handlers
   that cannot dispatch contextually are rejected.
5. `stage_loggers` pairs every plan with an existing logger or a new
   unregistered logger object, reading the registry without modifying it.

None of these steps mutate live logger state, so a builder preparation failure
leaves every pre-existing logger untouched by the builder. Code run earlier by
``dictConfig``, such as filter factory resolution, is outside this guarantee;
see [Transaction limits](#transaction-limits).

`manager::commit_configuration` then performs the entire transition under one
manager write lock. Under that lock it first rechecks registry capacity for
every configured name together with its missing ancestors, and registers those
ancestors, before touching any live logger. Both steps are fallible, but they
run before the first mutation, so a refusal leaves every logger exactly as it
was. The recheck is what makes the bound authoritative: another caller can
consume registry room between preparation and commit, and only a check made
under the same lock as the insertions can see that. Registering the ancestors
in the same commit means a later propagation lookup cannot find an incomplete
chain.

The commit then inserts staged loggers, applies each resolved plan with
whole-vector replacement, sets the supplied scalars, and publishes the runtime
registries and attachment metadata. Handler and filter vectors displaced by the
commit are returned to the caller rather than dropped in place: a handler's
`Drop` may flush output or join a worker thread, so teardown happens after the
manager lock is released and with the Python GIL released. Runtime mutation
uses the same teardown boundary, including for the previous runtime registry
snapshot.

Atomicity is a caller-perspective guarantee, not a global configuration lock.
Producers observe per-logger state through whole-vector swaps of `Arc` values.
When a producer propagates a record, it resolves the parent through
`manager::get_logger` and may wait while a commit holds the manager write lock.
A record already snapshotted onto a logger queue before a commit is not
retracted and will still reach the handlers captured in that snapshot.

**Figure: Configuration preparation and atomic commit.**

For screen readers: The caller starts `build_and_init()`. The builder validates
logger names, builds runtime components, prepares logger plans, stages logger
objects, and commits the configuration. Under the manager lock, the manager
applies logger state, disables omitted loggers, and publishes runtime
registries. It then returns displaced attachments so the builder can drop their
resources after the lock is released. Preparation errors return to the caller
without a commit.

```mermaid
sequenceDiagram
    participant Caller
    participant Builder as ConfigBuilder
    participant Manager
    participant Logger
    participant Resources

    Caller->>Builder: build_and_init()
    Builder->>Manager: validate_logger_names()
    Builder->>Resources: build_runtime_components()
    Builder->>Builder: prepare_logger_plan()
    Builder->>Manager: stage_loggers()
    Builder->>Manager: commit_configuration()
    activate Manager
    Manager->>Logger: apply prepared state
    Manager->>Logger: disable_omitted_loggers()
    Manager->>Manager: publish runtime registries
    deactivate Manager
    Manager-->>Builder: return displaced attachments
    Builder->>Resources: drop displaced resources after unlock
    Builder-->>Caller: success or preparation error
```

#### Disabled loggers

`disable_existing_loggers` uses an explicit per-logger `disabled` flag rather
than relying on emptied handler lists. A disabled logger rejects records in its
own producer path, so it emits nothing locally and nothing reaches its
ancestors: an omitted logger can no longer resume emission merely because an
ancestor handler exists. This matches the stdlib split: `Logger.isEnabledFor()`
checks the emitting logger's disabled flag, while `Logger.callHandlers()` walks
ancestor handlers without checking their disabled flags. Only the emitting
logger checks the flag, so an *enabled* logger still dispatches to its
ancestors exactly as before.

**Figure: Disabled logger rejection and enabled propagation.**

For screen readers: The producer's `log()` call returns `None` immediately when
its logger is disabled, before level checks, filters, formatting, or
propagation. When the logger is enabled, it creates the record, dispatches it
to local handlers, and propagates it to an ancestor, which dispatches it to its
handlers.

```mermaid
sequenceDiagram
    actor Producer
    participant Logger
    participant Ancestor
    participant Handler

    Producer->>Logger: log()
    alt logger disabled
        Logger-->>Producer: None
        Note over Logger,Handler: No level checks, filters, formatting, or propagation
    else logger enabled
        Logger->>Logger: log_record()
        Logger->>Handler: dispatch local record
        Logger->>Ancestor: propagate record
        Ancestor->>Handler: dispatch propagated record
    end
```

Commit targets are computed from the live registry under the lock, so a logger
registered by another caller between preparation and commit is disabled rather
than silently missed. The root logger and the keep set — every explicitly
configured logger together with its ancestors — are exempt. Targets are flagged
disabled before their handlers and filters are cleared, and only loggers named
explicitly in the configuration are re-enabled.

This differs from the standard library in three ways:

- Ancestors of configured loggers are kept. Stdlib `dictConfig` instead exempts
  descendants of explicitly named loggers from disabling. It still resets their
  level, clears their handlers, and enables propagation.
- Femtologging disables every omitted logger, including descendants of
  configured loggers. Stdlib `dictConfig` preserves those descendants through
  its child-logger exemption.
- Femtologging clears handlers and filters from omitted loggers as well as
  disabling them. Stdlib `dictConfig` leaves handler and filter attachments on
  other disabled loggers; its child-logger exemption clears handlers only.

#### Transaction limits

Three side effects sit outside the atomic guarantee. Records already queued or
snapshotted onto a logger before the commit are not retracted. Handler
construction happens during the builder's preparation, so it can open a file or
socket before a later preparation failure rejects the configuration. Factory
resolution happens earlier still, in the Python ``dictConfig`` translation
phase: when factories are enabled and processing reaches them, it resolves
dotted ``"()"`` targets and invokes both dotted and direct callables before
``build_and_init()`` is called. The builder's preparation itself never mutates
live logger state, but a rejected transaction applies none of its staged logger
changes; it does not restore logger state that a factory changed directly, nor
undo the effects of handler construction or factory resolution. See
[Filter factory trust boundary](users-guide.md#filter-factories-run-code).

### 3.2. Runtime mutation control plane

- **Dynamic Log Level Updates:** As outlined in the [Rust multithreaded
  logging framework for Python
  design](./rust-multithreaded-logging-framework-for-python-design.md), dynamic
  log-level changes for loggers will be a core feature, utilizing atomic
  operations in Rust for thread-safe updates. This will be exposed via methods
  on `FemtoLogger` instances (e.g., `logger.set_level()`).

- **Structured runtime mutation control plane:** Handler and filter mutation is
  now exposed through a dedicated `RuntimeConfigBuilder` paired with
  `LoggerMutationBuilder`, rather than overloading `LoggerConfigBuilder`.
  Runtime transactions accept every built-in Rust handler builder, including
  `HTTPHandlerBuilder`. `LoggerMutationBuilder` supports explicit collection
  mutation semantics for handlers and filters:

  - leave the collection unchanged
  - replace the collection with a specific ordered ID list
  - append IDs without rebuilding unchanged attachments
  - remove IDs by configuration identity
  - clear the collection entirely

- **Transactional apply semantics:** `RuntimeConfigBuilder.apply()` validates
  every requested ID, computes the full post-mutation attachment state in
  memory, and rejects declared definitions that this state cannot reach. It
  then builds the newly declared Rust-backed handlers and filters, and only
  then swaps the live logger attachments. If a failure occurs before the commit
  is applied, the prior runtime state remains intact.

- **Manager-owned runtime metadata:** The global manager now retains:

  - shared live handlers by configuration ID
  - shared live filters by configuration ID
  - per-logger attachment metadata for handler IDs and filter IDs applied
    through the structured configuration path

  This metadata allows targeted operations such as "remove handler `audit`"
  while keeping `FemtoLogger` hot-path storage as plain `Arc` collections.

- **Scope boundary:** Runtime mutation in 3.2.4 covers Rust-backed declarative
  handlers and filters plus optional `level` and `propagate` updates as part of
  the same transaction. Python callback filters, formatter hot-swapping, and
  other stdlib-parity work remain follow-on items.

- **Bootstrap compatibility:** `ConfigBuilder.build_and_init()` still performs
  full bootstrap-style replacement, but it now seeds the manager runtime
  metadata so later `RuntimeConfigBuilder` calls can mutate the live
  configuration safely.

### 3.2. Definition lifecycle and reachability

Handler and filter definitions owned by the manager are *reachable-only state*:
a published registry holds exactly those definitions that some logger in the
attachment graph references. This includes filters referenced by an attached
handler as well as filters attached directly to a logger. Dormant definitions
with a bounded lifecycle are not supported, and there is no unregister or
remove-definition operation. Detaching the last reference to a definition is
how a caller retires it.

- **Reachable-only registries:** After any runtime mutation, the handler and
  filter registries contain only the definitions reachable from the resulting
  logger attachment graph. Reachability is computed from the *planned*
  attachments, before anything is built, so a definition that cannot become
  reachable is never part of the transaction.

- **Unreferenced definitions are rejected, not dropped:** A
  `RuntimeConfigBuilder` transaction that declares a handler or filter the
  resulting logger graph cannot reach fails with `ConfigError::InvalidMutation`
  (`ValueError` in Python). The message lists the unreferenced handler IDs and
  filter IDs separately, so a misspelled ID is reported as a mistake rather
  than silently ignored. The check runs before construction, so a rejected
  transaction never opens a file, dials a socket, or spawns a worker thread —
  which is why the regression tests assert that no file appears on disk for a
  rejected file handler.

- **Define and attach in one transaction:** A definition is legal as long as
  the same transaction makes it reachable from a logger, directly or through
  one of its handlers. Defining and attaching are therefore a single atomic
  step; there is no window in which a new definition is published but
  unreferenced. Redefining an ID that the same transaction detaches from its
  last logger is rejected: the freshly built object would be unreachable and
  pruned immediately, so accepting it would report success while discarding the
  caller's work.

- **Last-reference pruning:** Removing the last reference to a definition
  removes it from the published registry in the same commit
  (`replace_runtime_state()`), not on a later sweep. Nothing has to be
  remembered for a future collection pass, because the registries are always
  consistent with the attachment graph.

- **Bootstrap builds everything, publishes only what is reachable:**
  `ConfigBuilder.build_and_init()` still constructs and validates every
  declared handler and filter, because a declaration error must surface even if
  the definition is unattached. Publication is narrower: only definitions the
  logger plans reach are committed to the manager registries.

- **Replacement releases the superseded object:** Replacing a definition under
  an existing ID builds the new object, publishes it under that ID, and drops
  the previous one once no logger and no in-flight record still references it.
  Reference counting is what makes the release prompt, and the logger's bounded
  flush timeout bounds how long an in-flight record can defer it. That timeout
  is a bound on *observing* the release, not a guarantee that a handler's
  worker thread has exited by then: file and HTTP handlers close their
  resources on a timeout-bounded path, so a test that waits for a `Weak`
  upgrade to fail may still see it succeed briefly while a worker winds down.
  Tests that need a hard barrier must drain the logger queue before asserting
  release.

## 4. Integration with Rust Ecosystem

`femtologging` integrates with the broader Rust logging ecosystem through both
the `log::Log` bridge and a `tracing_subscriber::Layer`, as described in the
[Rust multithreaded logging framework for Python design](./rust-multithreaded-logging-framework-for-python-design.md).
Both adapters route into the same `FemtoLogger` and handler pipeline, so Rust
events respect the same logger hierarchy, level filtering, propagation, and
Python-visible `handle_record` metadata that ordinary femtologging records use.
The tracing layer stores structured event fields in `metadata.key_values` and
merges active span fields under deterministic `span.<depth>.*` keys, keeping
the Python-side configuration and handler story consistent across native and
Rust-emitted records. This ensures that `femtologging` can serve as a
high-performance backend for applications already using these established
facades, without requiring them to switch their logging calls.

## 5. Implementation Notes

The initial implementation introduces `ConfigBuilder`, `LoggerConfigBuilder`,
`FormatterBuilder`, `FileHandlerBuilder`, and `StreamHandlerBuilder` with
fluent, chainable methods exposed to Python via `PyO3`. `build_and_init`
constructs each configured handler once, wraps it in an `Arc`, and attaches it
to the appropriate loggers.

Threaded components, such as `FemtoLogger` and `FemtoStreamHandler`, wrap their
internal `JoinHandle` and channel receivers in `parking_lot::Mutex` guards.
This design makes each struct implement `Send` and `Sync`, so loggers and
handlers can be shared safely across threads without resorting to `unsafe`
code. Compile‑time assertions in `rust_extension/tests/send_sync.rs` enforce
these guarantees.

## 6. Logger Propagation

Logger propagation controls whether log records emitted by a child logger are
forwarded to ancestor loggers in the hierarchy. This mirrors the behaviour of
Python's standard `logging.Logger.propagate` attribute.

### 6.1. Propagation Semantics

Each `FemtoLogger` maintains a `propagate` flag (default: `true`). When a
logger emits a record:

1. The record passes through the logger's level check and filters.
2. If accepted, the record is dispatched to the logger's own handlers.
3. If `propagate` is `true` and the logger has a parent, the record is
   **cloned** and forwarded to the parent's `dispatch_to_handlers()` method.
4. The parent applies the same propagation logic, creating a chain that
   continues up to the root logger.

The root logger's `propagate` flag is effectively a no-op since it has no
parent, but it can still be set without error for API consistency.

### 6.2. Thread-Safe Implementation

The `propagate` flag is stored as an `AtomicBool` with `SeqCst` (sequentially
consistent) memory ordering:

```rust
propagate: AtomicBool,

pub fn propagate(&self) -> bool {
    self.propagate.load(Ordering::SeqCst)
}

pub fn set_propagate(&self, flag: bool) {
    self.propagate.store(flag, Ordering::SeqCst);
}
```

`SeqCst` ordering ensures immediate visibility of propagation changes across
all threads. While `Release`/`Acquire` pairs would suffice for correctness,
`SeqCst` provides simpler reasoning about cross-thread behaviour and the
performance difference is negligible for this infrequently toggled flag.

### 6.3. Record Cloning Strategy

Before propagating, the record is cloned:

```rust
let parent_record = self.should_propagate_to_parent().then(|| record.clone());
self.send_to_local_handlers(record);
if let Some(pr) = parent_record {
    self.handle_parent_propagation(pr);
}
```

This ensures that:

- The original record is consumed by the child's handlers without aliasing.
- The parent receives an independent copy, avoiding ownership conflicts.
- Handler modifications to the record (if any) do not affect the propagated
  copy.

The clone occurs only when propagation is enabled, avoiding unnecessary
allocations when `propagate=false`.

### 6.4. Parent Resolution

Parent loggers are resolved through the global `Manager` registry using dotted
name semantics:

- `"a.b.c"` → parent is `"a.b"`
- `"a.b"` → parent is `"a"`
- `"a"` → parent is `"root"`
- `"root"` → no parent

Parent resolution requires acquiring the GIL (Global Interpreter Lock) to
access the `Py<FemtoLogger>` references stored in the manager. This is
acceptable because:

- Propagation is a relatively infrequent operation compared to local dispatch.
- The GIL acquisition is brief (just a HashMap lookup).
- Most applications have shallow logger hierarchies (2-4 levels).

### 6.5. Configuration API

Propagation can be configured via the builder API:

```python
LoggerConfigBuilder().with_level("DEBUG").with_propagate(False)
```

Or through `dictConfig`:

```python
femtologging.dictConfig({
    "version": 1,
    "loggers": {"worker": {"level": "DEBUG", "propagate": False}},
    "root": {"level": "INFO"},
})
```

Or at runtime:

```python
logger = femtologging.get_logger("worker")
logger.set_propagate(False)  # Disable propagation
```

### 6.6. Design Decisions

1. **Default `true`**: Matches Python `logging` semantics where propagation is
   enabled by default, ensuring records reach the root handler unless
   explicitly disabled.

2. **Clone before propagate**: Avoids ownership issues and allows handlers to
   mutate records without affecting propagation. The alternative (passing
   references) would require complex lifetime management across the async
   worker threads.

3. **Recursive dispatch**: Rather than accumulating handlers and dispatching
   once, each ancestor logger runs its own `dispatch_to_handlers()`. This
   preserves per-logger filter semantics and simplifies the implementation.

4. **SeqCst ordering**: Chosen for simplicity over minimal performance gains
   from weaker orderings. The flag is rarely toggled after initial
   configuration.

### 6.7. Propagation Flow Diagram

The following diagram illustrates how a log record flows through the logger
hierarchy when propagation is enabled:

```mermaid
sequenceDiagram
    participant Child as Child Logger
    participant Parent as Parent Logger
    participant Root as Root Logger
    participant Handler as Handler

    Child->>Child: Log message<br/>(propagate=true)
    activate Child

    rect rgb(220, 240, 255)
    note over Child,Handler: Child handler processes (if attached)
    Child->>Handler: Emit to handler
    end

    rect rgb(240, 255, 240)
    note over Child,Root: Propagation phase
    Child->>Parent: Check propagate flag
    alt propagate enabled
        Parent->>Parent: Process message
        Parent->>Root: Propagate upward
        Root->>Root: Process message
        Root->>Handler: Emit to root handler
    else propagate disabled
        note over Parent,Root: Stop propagation
    end
    end

    deactivate Child
```

**Figure 6.1:** Log record propagation through a three-level logger hierarchy.
When a child logger emits a record with `propagate=true`, the record first
passes through any local handlers, then propagates to the parent logger. Each
ancestor applies its own handler filters and handlers before forwarding the
record further up the chain until the root logger is reached. Logger filters do
not run during propagation, matching CPython.

## 7. Testing and Benchmarking Coverage

- **Rust unit tests:** `rust_extension/src/config/config_tests.rs` now includes
  `rstest` cases guaranteeing that `ConfigBuilder.with_default_level` applies
  consistently to both the root logger and descendant loggers that omit an
  explicit level. These tests guard the canonical builder behaviour that
  `basicConfig` and `dictConfig` rely upon.

- **Python behavioural tests:** `tests/features/config_compat.feature` with
  step definitions in `tests/test_config_compat.py` exercises
  builder/dictConfig round‑trips and asserts that `basicConfig` emits the exact
  snapshots produced by the equivalent builder configuration. The scenarios
  cover both the happy path (schema round‑trip) and an unhappy path (tampering
  with `root`), using `syrupy` snapshots for regression protection.

- **Benchmarking:** `rust_extension/benches/config.rs` introduces the initial
  `criterion` suite. It benchmarks `ConfigBuilder.build_and_init`, the Python
  `basicConfig` helper (configured for `stdout`), and translating a builder
  schema through `dictConfig`. This gives a baseline for configuration
  throughput while keeping the builder as the canonical source of truth.

### `collect_items` helper flow

The `ConfigBuilder` uses a `collect_items` helper to deduplicate identifiers,
report unknown IDs, and return the matched objects. Duplicate identifiers are
reported once. Callers clear any existing entries on the logger and attach the
returned items. The flow is outlined below:

```mermaid
flowchart TD
    A["Start collect_items"] --> B["Initialize seen, dup, items"]
    B --> C["For each id in ids"]
    C --> D{Is id in seen?}
    D -- Yes --> E["Record id in dup if first duplicate"]
    D -- No --> F["Try to get object from pool"]
    F --> G{Object found?}
    G -- No --> H["Return UnknownId error"]
    G -- Yes --> I["Add object to items"]
    E --> C
    I --> C
    C --> J["All ids processed"]
    J --> K{dup is empty?}
    K -- No --> L["Return dup_err(dup)"]
    K -- Yes --> M["Return items"]
```

[^adr003]: [ADR 0003: Python stdlib filter parity support](./adrs/adr-0003-python-stdlib-filter-parity.md)
