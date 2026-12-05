"""Typed interface for the PyO3 ``femtologging._femtologging_rs`` module.

The interface exposes ``FemtoLogger`` and its structured logging fields.
"""

import collections.abc as cabc
import datetime as dt
import types
import typing as typ

Callable = cabc.Callable
Mapping = cabc.Mapping
_Any = typ.Any
Final = typ.Final
Literal = typ.Literal
Self = typ.Self
Union = typ.Union
PolicyName = typ.Literal["drop", "block", "timeout"]

FemtoLevel: _Any
LevelName = Literal["TRACE", "DEBUG", "INFO", "WARN", "WARNING", "ERROR", "CRITICAL"]
LevelArg = Union[LevelName, FemtoLevel]

ExcInfo = Union[
    bool,
    BaseException,
    tuple[type[BaseException], BaseException, types.TracebackType | None],
    tuple[None, None, None],
    None,
]
StructuredValue = str | int | float | bool | None
StructuredFields = Mapping[str, StructuredValue]
_FormatterCallback = Callable[[cabc.Mapping[str, object]], str]

class FemtoLogger:
    """A high-performance logger implemented in Rust."""

    def __init__(self, name: str) -> None: ...
    @property
    def parent(self) -> str | None: ...
    @property
    def level(self) -> str: ...
    @property
    def propagate(self) -> bool: ...
    @property
    def disabled(self) -> bool:
        """Whether configuration has disabled this logger.

        A disabled logger rejects its own records and reports every level as
        disabled. A later full configuration that names the logger enables it
        again.

        """
        ...
    def log(
        self,
        level: LevelArg,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        exc_info: ExcInfo = None,
        stack_info: bool = False,
        extra: StructuredFields | None = None,
    ) -> str | None:
        """Log a message at the given level.

        Parameters
        ----------
        level
            The log level (e.g., "INFO", "ERROR").
        message
            The log message.
        exc_info
            Optional exception information. Accepts:
            - ``True``: Capture the current exception via ``sys.exc_info()``.
            - An exception instance: Capture that exception's traceback.
            - A 3-tuple ``(type, value, traceback)``: Use directly.
        stack_info
            If ``True``, capture the current call stack.
        extra
            Optional structured fields. These override active scoped context
            fields with the same key. Reserved names that collide with built-in
            record fields raise ``ValueError``.

        Returns
        -------
        str | None
            The formatted log message if the logger is enabled and the record
            passes level and filter checks, otherwise ``None``. A disabled
            logger returns ``None`` without processing or propagating the record.

        Raises
        ------
        TypeError
            If *extra* is not a mapping or a value is not a supported scalar.
        ValueError
            If *extra* contains a reserved name or exceeds the structured-field
            size limits.

        """
        ...
    def set_level(self, level: LevelArg) -> None: ...
    def set_propagate(self, flag: bool) -> None: ...
    def add_handler(self, handler: object) -> None: ...
    def remove_handler(self, handler: object) -> bool: ...
    def clear_handlers(self) -> None: ...
    def clear_filters(self) -> None: ...
    def get_dropped(self) -> int: ...
    def get_context_capture_failures(self) -> int:
        """Return the number of context-capture failures recorded by the logger.

        Returns
        -------
        int
            The number of context-capture failures recorded by the logger.

        """
        ...
    def get_context_dropped(self) -> int:
        """Return records dropped because Rust context validation failed."""
        ...
    def get_message_format_errors(self) -> int:
        """Return how many message conversions failed ordinarily.

        Each contained conversion failure increments this once, including a
        template or argument-count limit and a recursive conversion attempt.
        Fatal exceptions propagate instead and are not counted here.
        """
        ...
    def get_message_truncations(self) -> int:
        """Return how many successful messages were clipped by the budget."""
        ...
    def get_disabled_drops(self) -> int:
        """Return records refused because configuration disabled the logger.

        The counter rises only for records aimed at a logger that
        ``disable_existing_loggers`` has disabled. A later configuration that
        names the logger re-enables it and stops the rise.

        """
        ...
    def get_flush_diagnostics(self) -> dict[str, int]:
        """Return this logger's fixed-cardinality flush barrier counters.

        The result always has the same attempt, confirmation, failure-stage,
        and elapsed-time keys. Values are best-effort snapshots read from
        relaxed atomics, so concurrent updates may be observed at different
        instants. Keys contain no logger names, paths, messages, or payloads.
        Applications can poll these values from a metrics adapter; exporting
        them to a shared backend remains the application's responsibility.
        """
        ...
    def flush_handlers(self) -> bool:
        """Flush all handlers, returning ``True`` on success.

        Resolves dispatch state and checks the handler list. With handlers, it
        queues a marker behind accepted records and snapshots the handlers
        before allowing the worker to run their callbacks. With no handlers, it
        checks only this logger's in-flight work. One absolute 2 s deadline
        covers dispatch resolution, marker enqueue, the handler-list lock,
        worker acknowledgement, and all handler flushes.
        Built-in handlers retain their shorter configured timeouts. The
        interpreter is released across the barrier so a worker blocked on a
        Python handler can make progress. PyO3 reacquires it before returning
        to Python. CPython controls that handoff, so interpreter contention
        can delay the Python return beyond the Rust barrier deadline. If the
        handoff completes late, the result is ``False`` even though the Python
        call cannot return until CPython makes the interpreter available.

        A custom Rust handler must override ``flush_until()`` and honour its
        deadline. The default returns ``False`` without calling legacy
        synchronous ``flush()``, because arbitrary synchronous code cannot be
        preempted. A user-defined Python handler is asked to flush itself: the
        barrier calls its callable ``flush`` method. A handler with no callable
        ``flush`` opts out and is confirmed once the record reaches it, while
        one whose ``flush`` raises or returns a falsy value other than
        ``None`` reports failure; ``None`` counts as success, as
        Python's flush protocol reports success that way. The exception
        text is never printed in case it quotes a record. The call runs
        synchronously on the worker, so the deadline bounds the wait for
        the answer rather than the duration of the handler's own flush.
        Flush callbacks run on the worker without the handler-list
        lock. Every handler in the snapshot is offered the budget that remains
        even after an earlier one reports failure, so one broken handler does
        not leave records buffered in the handlers after it. A removed handler
        stays alive in the queued snapshot until the worker releases it; its
        destructor does not run on the flush caller. Later additions
        participate in the next call. In normal builds, logger drop waits only
        for its own in-flight records, with the existing bounded drain
        timeout; it does not join the process-wide worker. A callback that
        violates its deadline can keep that worker occupied and retain the
        handler after this call returns ``False``. Loom models join their
        logger-owned worker.
        Concurrent flush calls use independent deadlines and the existing
        bounded queue. The barrier starts no helper threads or tasks, so
        repeated failures do not leave detached work. Shutdown that closes
        the queue before acknowledgement returns ``False``.
        Handler changes completed before the snapshot are reflected in this
        barrier. A handler removed after the snapshot remains alive until the
        worker releases it; additions after the snapshot participate in the
        next call.

        Returns ``False`` when the snapshot, marker enqueue, acknowledgement,
        or any built-in or custom Rust handler flush is not confirmed by the
        shared deadline; when the worker has exited; or when a handler reports
        failure or does not implement the deadline-aware contract. A
        user-defined Python handler is confirmed when its callable ``flush``
        returns ``None`` or a truthy value; a handler with no callable
        ``flush`` is confirmed once the record reaches it; a ``flush`` that
        raises or returns another falsy value reports failure.

        """
        ...
    def isEnabledFor(self, level: LevelArg) -> bool:  # ruff: ignore[invalid-function-name]  # TODO(#343): camelCase for stdlib compat
        """Return ``True`` if *level* passes and the logger is not disabled.

        A disabled logger returns ``False`` for every level.
        """
        ...
    def debug(
        self,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        exc_info: ExcInfo = None,
        stack_info: bool = False,
        extra: StructuredFields | None = None,
    ) -> str | None:
        """Log *message* at DEBUG level.  See ``log()`` for parameters."""
        ...
    def info(
        self,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        exc_info: ExcInfo = None,
        stack_info: bool = False,
        extra: StructuredFields | None = None,
    ) -> str | None:
        """Log *message* at INFO level.  See ``log()`` for parameters."""
        ...
    def warning(
        self,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        exc_info: ExcInfo = None,
        stack_info: bool = False,
        extra: StructuredFields | None = None,
    ) -> str | None:
        """Log *message* at WARNING level.  See ``log()`` for parameters."""
        ...
    def error(
        self,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        exc_info: ExcInfo = None,
        stack_info: bool = False,
        extra: StructuredFields | None = None,
    ) -> str | None:
        """Log *message* at ERROR level.  See ``log()`` for parameters."""
        ...
    def critical(
        self,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        exc_info: ExcInfo = None,
        stack_info: bool = False,
        extra: StructuredFields | None = None,
    ) -> str | None:
        """Log *message* at CRITICAL level.  See ``log()`` for parameters."""
        ...
    def _exception_impl(
        self,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        exc_info: ExcInfo = True,
        stack_info: bool = False,
    ) -> str | None:
        """Low-level Rust backend for ``exception()``.

        Callers should use ``exception()`` instead.

        """
        ...
    # NOTE: exception() is monkey-patched by _compat.py at import time.
    # Stub declared here so type-checkers see it on the class.
    def exception(
        self,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        exc_info: ExcInfo = True,
        stack_info: bool = False,
    ) -> str | None:
        """Log *message* at ERROR with ``exc_info`` defaulting to ``True``.

        Automatically captures the active exception unless ``exc_info``
        is explicitly set to ``False`` or ``None``.  See ``log()`` for
        the full parameter reference.

        """
        ...

FemtoHandler: _Any
FemtoStreamHandler: _Any
FemtoFileHandler: _Any
FemtoSocketHandler: _Any
FemtoHTTPHandler: _Any

class OverflowPolicy:
    @staticmethod
    def drop() -> OverflowPolicy: ...
    @staticmethod
    def block() -> OverflowPolicy: ...
    @staticmethod
    def timeout(timeout_ms: int) -> OverflowPolicy: ...

class _NamedLogFn(typ.Protocol):
    """Shared call signature for module-level log helpers."""

    def __call__(
        self,
        message: object,
        /,
        *args: object,
        message_style: typ.Literal["%", "{"] = "%",
        name: str | None = ...,
    ) -> str | None: ...

class _HandlerBuilderBase[H_co]:
    def as_dict(self) -> dict[str, object]: ...
    def build(self) -> H_co: ...

class _FileHandlerBuilderBase[H_co](_HandlerBuilderBase[H_co]):
    def with_capacity(self, capacity: int) -> Self: ...
    def with_flush_after_records(self, interval: int) -> Self: ...
    def with_formatter(
        self,
        formatter: str | FormatterBuilder | _FormatterCallback,
    ) -> Self: ...
    def with_filters(self, filters: list[str]) -> Self: ...
    def with_backup_count(self, count: int) -> Self: ...
    def with_overflow_policy(self, policy: OverflowPolicy) -> Self: ...

class _NetworkHandlerBuilderBase[H_co](_HandlerBuilderBase[H_co]):
    def with_capacity(self, capacity: int) -> Self: ...
    def with_connect_timeout_ms(self, timeout_ms: int) -> Self: ...
    def with_write_timeout_ms(self, timeout_ms: int) -> Self: ...
    def with_backoff(self, config: BackoffConfig) -> Self: ...
    def with_filters(self, filters: list[str]) -> Self: ...

class _BaseHandlerOptions:
    capacity: int
    flush_interval: int
    policy: PolicyName

    def __init__(
        self,
        capacity: int = ...,
        flush_interval: int = ...,
        policy: PolicyName = ...,
    ) -> None: ...

class HandlerOptions(_BaseHandlerOptions):
    max_bytes: int
    backup_count: int

    def __init__(
        self,
        capacity: int = ...,
        flush_interval: int = ...,
        policy: PolicyName = ...,
        rotation: tuple[int, int] | None = ...,
    ) -> None: ...

ROTATION_VALIDATION_MSG: Final[str]
TIMED_ROTATION_VALIDATION_MSG: Final[str]
EXCEPTION_SCHEMA_VERSION: Final[int]

class StreamHandlerBuilder:
    def __init__(self) -> None: ...
    @staticmethod
    def stdout() -> StreamHandlerBuilder: ...
    @staticmethod
    def stderr() -> StreamHandlerBuilder: ...
    def with_capacity(self, capacity: int) -> Self: ...
    def with_flush_after_ms(self, flush_ms: int) -> Self: ...
    def with_formatter(
        self,
        formatter: str | FormatterBuilder | _FormatterCallback,
    ) -> Self: ...
    def with_filters(self, filters: list[str]) -> Self: ...
    def as_dict(self) -> dict[str, object]: ...
    def build(self) -> FemtoStreamHandler: ...

class FileHandlerBuilder:
    def __init__(self, path: str) -> None: ...
    def with_capacity(self, capacity: int) -> Self: ...
    def with_filters(self, filters: list[str]) -> Self: ...
    def with_flush_after_records(self, interval: int) -> Self: ...
    def with_overflow_policy(self, policy: OverflowPolicy) -> Self: ...
    def with_formatter(
        self,
        formatter: str | FormatterBuilder | _FormatterCallback,
    ) -> Self: ...
    def as_dict(self) -> dict[str, object]: ...
    def build(self) -> FemtoFileHandler: ...

class FemtoRotatingFileHandler:
    def __init__(
        self,
        path: str,
        options: HandlerOptions | None = ...,
    ) -> None: ...
    @property
    def max_bytes(self) -> int: ...
    @property
    def backup_count(self) -> int: ...
    def handle(self, logger: str, level: LevelArg, message: str) -> None: ...
    def flush(self) -> bool:
        """Flush queued records to disk (1 s timeout).

        Returns ``True`` on success, ``False`` when closed or
        timed out.

        """
        ...
    def close(self) -> None: ...
    def wait_diagnostics(self) -> dict[str, int]:
        """Return the bounded counters for the Python-facing waits.

        The key set is fixed: one counter per ``handle()``, ``flush()``, and
        ``close()`` outcome, plus ``total_wait_micros`` and
        ``max_wait_micros``.

        """
        ...

class RotatingFileHandlerBuilder(_FileHandlerBuilderBase[FemtoRotatingFileHandler]):
    def __init__(self, path: str) -> None: ...
    def with_max_bytes(self, max_bytes: int) -> Self: ...

class TimedHandlerOptions(_BaseHandlerOptions):
    when: str
    interval: int
    backup_count: int
    utc: bool

    def __init__(
        self,
        capacity: int = ...,
        flush_interval: int = ...,
        policy: PolicyName = ...,
        when: str = ...,
        interval: int = ...,
        backup_count: int = ...,
        utc: bool = ...,
        at_time: dt.time | None = ...,
    ) -> None: ...
    @property
    def at_time(self) -> str | None: ...

class FemtoTimedRotatingFileHandler:
    def __init__(
        self,
        path: str,
        options: TimedHandlerOptions | None = ...,
    ) -> None: ...
    @property
    def when(self) -> str: ...
    @property
    def interval(self) -> int: ...
    @property
    def backup_count(self) -> int: ...
    @property
    def utc(self) -> bool: ...
    @property
    def at_time(self) -> str | None: ...
    def handle(self, logger: str, level: LevelArg, message: str) -> None: ...
    def flush(self) -> bool: ...
    def close(self) -> None: ...
    def wait_diagnostics(self) -> dict[str, int]:
        """Return the bounded counters for the Python-facing waits.

        The key set is fixed: one counter per ``handle()``, ``flush()``, and
        ``close()`` outcome, plus ``total_wait_micros`` and
        ``max_wait_micros``.

        """
        ...

class TimedRotatingFileHandlerBuilder(
    _FileHandlerBuilderBase[FemtoTimedRotatingFileHandler]
):
    def __init__(
        self,
        path: str,
        options: TimedHandlerOptions | None = ...,
    ) -> None: ...
    def with_when(self, when: str) -> Self: ...
    def with_interval(self, interval: int) -> Self: ...
    def with_utc(self, use_utc: bool) -> Self: ...
    def with_at_time(self, at_time: dt.time | None) -> Self: ...

class BackoffConfigDict(typ.TypedDict, total=False):
    """Configuration options for exponential backoff retry behaviour."""

    base_ms: int | None
    cap_ms: int | None
    reset_after_ms: int | None
    deadline_ms: int | None

class BackoffConfig:
    def __init__(self, config: BackoffConfigDict | None = None) -> None: ...

class SocketHandlerBuilder(_NetworkHandlerBuilderBase[FemtoSocketHandler]):
    def __init__(self) -> None: ...
    def with_tcp(self, host: str, port: int) -> Self: ...
    def with_unix_path(self, path: str) -> Self: ...
    def with_max_frame_size(self, size: int) -> Self: ...
    def with_tls(self, domain: str | None = ..., *, insecure: bool = ...) -> Self: ...

class HTTPBasicAuthConfig(typ.TypedDict):
    """HTTP Basic authentication options for :class:`HTTPHandlerBuilder`."""

    username: str
    password: str

class HTTPTokenAuthConfig(typ.TypedDict):
    """Bearer authentication options for :class:`HTTPHandlerBuilder`."""

    token: str

class HTTPHandlerBuilder(_NetworkHandlerBuilderBase[FemtoHTTPHandler]):
    def __init__(self) -> None: ...
    def with_endpoint(self, url: str, method: str = ...) -> Self: ...
    # Deprecated: use with_endpoint(url) instead.
    def with_url(self, url: str) -> Self: ...
    # Deprecated: use with_endpoint(url, method) instead.
    def with_method(self, method: str) -> Self: ...
    def with_auth(self, config: HTTPBasicAuthConfig | HTTPTokenAuthConfig) -> Self: ...
    # Deprecated: use with_auth({"username": ..., "password": ...}) instead.
    def with_basic_auth(self, username: str, password: str) -> Self: ...
    # Deprecated: use with_auth({"token": ...}) instead.
    def with_bearer_token(self, token: str) -> Self: ...
    def with_headers(self, headers: Mapping[str, str]) -> Self: ...
    def with_json_format(self) -> Self: ...
    def with_record_fields(self, fields: list[str]) -> Self: ...
    def with_filters(self, filters: list[str]) -> Self: ...

ConfigBuilder: _Any
LoggerConfigBuilder: _Any

class LevelFilterBuilder:
    def __init__(self) -> None: ...
    def with_max_level(self, level: LevelArg) -> Self: ...
    def with_min_level(self, level: LevelArg) -> Self: ...
    def as_dict(self) -> dict[str, object]: ...
    def build(self) -> object: ...

class NameFilterBuilder:
    def __init__(self) -> None: ...
    def with_prefix(self, prefix: str) -> Self: ...
    def as_dict(self) -> dict[str, object]: ...
    def build(self) -> object: ...

class PythonCallbackFilterBuilder:
    def __init__(self, callback: object, /) -> None: ...
    def as_dict(self) -> dict[str, object]: ...

RuntimeFilterBuilder = (
    LevelFilterBuilder | NameFilterBuilder | PythonCallbackFilterBuilder
)
RuntimeHandlerBuilder = (
    StreamHandlerBuilder
    | FileHandlerBuilder
    | RotatingFileHandlerBuilder
    | TimedRotatingFileHandlerBuilder
    | SocketHandlerBuilder
    | HTTPHandlerBuilder
)

class LoggerMutationBuilder:
    def __init__(self) -> None: ...
    def with_level(self, level: LevelArg) -> Self: ...
    def with_propagate(self, propagate: bool) -> Self: ...
    def replace_handlers(self, ids: list[str]) -> Self: ...
    def append_handlers(self, ids: list[str]) -> Self: ...
    def remove_handlers(self, ids: list[str]) -> Self: ...
    def clear_handlers(self) -> Self: ...
    def replace_filters(self, ids: list[str]) -> Self: ...
    def append_filters(self, ids: list[str]) -> Self: ...
    def remove_filters(self, ids: list[str]) -> Self: ...
    def clear_filters(self) -> Self: ...
    def as_dict(self) -> dict[str, object]: ...

class RuntimeConfigBuilder:
    def __init__(self) -> None: ...
    def with_filter(self, fid: str, builder: RuntimeFilterBuilder) -> Self: ...
    def with_handler(self, hid: str, builder: RuntimeHandlerBuilder) -> Self: ...
    def with_logger(self, lname: str, builder: LoggerMutationBuilder) -> Self: ...
    def with_root_logger(self, builder: LoggerMutationBuilder) -> Self: ...
    def apply(self) -> None:
        """Apply this transaction to the live runtime configuration.

        The unreferenced-definition check runs before any handler is built, so
        a rejected transaction does not open files, connect sockets, or spawn
        worker threads.

        Raises
        ------
        ValueError
            If the transaction declares a handler or filter that no logger in
            the resulting attachment graph references. Attach every definition
            in the same transaction, or leave it out.
        KeyError
            If an attachment references an id that neither the manager nor this
            transaction supplies.
        """

    def as_dict(self) -> dict[str, object]: ...

class FormatterBuilder:
    def __init__(self) -> None: ...
    def with_format(self, format_string: str) -> Self: ...
    def with_datefmt(self, datefmt: str) -> Self: ...
    def as_dict(self) -> dict[str, object]: ...

FilterBuildError: type[Exception]
HandlerConfigError: type[Exception]
HandlerIOError: type[Exception]

hello: _Any
get_logger: _Any
reset_manager_py: _Any

# Test-only hooks (`*_for_test`, `_emit_rust_*`, `_install_test_*`) are
# deliberately absent: they exist only in builds compiled with `test-util`, so
# declaring them here would promise production wheels an API they do not have.
# Tests reach them through `getattr` and skip when the feature is missing.

setup_rust_logging: Callable[[], None]
setup_rust_tracing: Callable[[], None]

debug: _NamedLogFn
"""Log a message at DEBUG level via the root logger (or named logger)."""
info: _NamedLogFn
"""Log a message at INFO level via the root logger (or named logger)."""
warn: _NamedLogFn
"""Log a message at WARN level via the root logger (or named logger)."""
error: _NamedLogFn
"""Log a message at ERROR level via the root logger (or named logger)."""

def _validate_log_context(context: dict[str, str]) -> None: ...
def parse_ini_file(
    path: str, encoding: str | None = ...
) -> list[tuple[str, list[tuple[str, str]]]]:
    """Read, decode, and parse a ``fileConfig`` INI source.

    ``path`` must name a regular file; symlinks to regular files are followed,
    while directories, devices, FIFOs, and sockets raise ``OSError``. Sources
    larger than 1 MiB (1,048,576 bytes) raise ``RuntimeError`` before decoding
    or parsing. A failed read leaves the live logger configuration unchanged.
    """
    ...

# @codescene(disable:"Excess Number of Function Arguments") Keep named API (2026-10-26)
def filter_frames(
    payload: Mapping[str, _Any],
    *,
    exclude_filenames: list[str] | None = ...,
    exclude_functions: list[str] | None = ...,
    max_depth: int | None = ...,
    exclude_logging: bool = ...,
    max_exception_depth: int = ...,
    max_exception_nodes: int = ...,
) -> dict[str, _Any]:
    """Return *payload* with frames filtered.

    ``max_depth`` limits frames retained in each payload. Exception-graph
    traversal is separately bounded by ``max_exception_depth`` (default 1000)
    and ``max_exception_nodes`` (default 10,000).

    Cyclic exception graphs and exceeded graph limits raise ``ValueError``.
    Malformed frames or exception edges raise ``TypeError``. Negative or
    oversized integer limits raise ``OverflowError``.
    """
    ...

def get_logging_infrastructure_patterns() -> list[str]:
    """Return filename patterns used by *exclude_logging*."""
    ...
