# RFC 0008: Picologging handler adapter

## Preamble

- **RFC number:** 0008
- **Status:** Proposed
- **Created:** 2026-12-10
- **Tracking issue:** [#733](https://github.com/leynos/femtologging/issues/733)
- **Decision records:** [ADR 0020][adr0020] (accepted 2026-12-10), building on
  [ADR 0015][adr0015] (Python call-site fields, Proposed in the current tree)
  and [ADR 0019][adr0019] (configurable third-party handlers)

## Summary

Add an explicit, optional `PicologgingHandlerAdapter` beside
`StdlibHandlerAdapter`. The adapter wraps one picologging `Handler` instance,
builds a picologging `LogRecord` from the femtologging record dictionary,
applies the handler's own level, and calls the wrapped `handle()` once on a
shared dispatch worker. Picologging remains optional: importing femtologging
never imports it.

The adapter requires exclusive ownership of each wrapped handler. It rejects a
second wrapping of the same handler, and it rejects a picologging formatter
that uses `asctime` without `datefmt` before any native formatting runs.
Release also depends on the caller-location contract in
[RFC 0005 (Python call-site fields)][rfc0005]. Until that contract ships, the
adapter reports location as unknown rather than inventing it.

This RFC turns the direction in ADR 0020 into an implementation contract. It
covers the field matrix, the optional-dependency boundary, the translation
shared with the stdlib adapter, threading and ownership, failure and lifecycle
rules, migration limits and the evidence required before release. It makes no
production change.

## Problem

Applications moving from picologging must rewrite every custom handler. A
picologging handler subclasses `picologging.Handler` and overrides
`emit(record)` with a picologging `LogRecord` [^1]. A femtologging handler
implements `handle(logger, level, message)` and, optionally,
`handle_record(record)`. The [migration guide][migration] states that the only
bridge, `StdlibHandlerAdapter`, takes a `logging.Handler`, so a picologging
subclass "must be restated against the standard library first".

Restating a handler means rewriting its `emit()` body against a different
record type. That rewrite is unnecessary for handlers whose logic can stay as
it is, and it is the gap this RFC closes.

## Current state

- [`StdlibHandlerAdapter`][adapter] requires a `logging.Handler` and raises
  `TypeError` otherwise. Its `handle_record()` builds a record with
  `_make_log_record()`, compares the record's level with the wrapped handler's
  `level`, and calls the wrapped `handle()` once. The base `Handler.handle()`
  applies filters and takes the handler lock before `emit()` [^2]. Its static
  `handle()` only warns, because the native route requires a callable `handle`
  attribute.
- [`_make_log_record()`][record] sets `pathname` and `lineno` from
  `metadata.filename` and `metadata.line_number`, substituting `"<unknown>"` and
  `0` only when a key is missing. It sets `msg` to the final text, `args` to
  `()` and `exc_info` to `None`, and it fills `exc_text` and `stack_info` from
  rendered payloads. It does not set `funcName`. Structured fields are copied
  into `__dict__` unless the key already exists on the record.
- Level translation lives in `_FEMTO_TO_STDLIB_LEVEL` and `_stdlib_levelno()` in
  the same module. The fallback is `WARNING` when neither `levelno` nor `level`
  resolves. `_ensure_trace_level()` registers the `TRACE` name.
- Native record dictionaries come from `record_to_dict()` in
  [`formatter/python.rs`][py-format]. It always writes `filename` and
  `line_number`, taking the `RecordMetadata::default()` values (`""` and `0`)
  when no location was captured. It writes `thread_name` as `None` when the
  thread is unnamed, and `thread_id` as a Rust debug string. The metadata
  carries no function name and no process field; see
  [`log_record.rs`][log-record].
- Source location is captured on one path only. `capture_python_caller()` in
  [`convenience_functions.rs`][convenience] fills `filename`, `line_number` and
  `module_path` for the module-level convenience functions. Direct logger calls
  build default metadata in [`logger/convenience_methods.rs`][conv-methods].
- Native handlers are dispatched by `PyHandler` in
  [`logger/py_handler/mod.rs`][py-handler]. `validate_handler()` requires a
  callable `handle` attribute. `PyHandler::new()` checks once for a callable
  `handle_record` and prefers it over the three-argument `handle`.
- The [users' guide][guide] states that an exception raised by a Python handler
  is printed and the next record is handled. It also states that `flush()` runs
  on the dispatch worker, and that queued records keep the handler list they
  were queued with.
- Picologging is not a dependency. [`pyproject.toml`][pyproject] declares
  `dependencies = []`, has no optional-dependency table, and requires Python
  3.12 or later. [`benchmarks/pyproject.toml`][bench-pyproject] pins
  `picologging==0.9.3` for its own environment. The source-side baseline runner,
  [`tests/picologging_baseline.py`][baseline], runs migration-guide examples
  under an explicitly chosen interpreter, and
  [`tests/picologging_baseline_support.py`][baseline-support] pins picologging
  `0.9.3` and CPython `3.12`.

### Discrepancies with ADR 0020

The code was checked against ADR 0020. None of the differences below changes
the decision, but each one has a resolution in this RFC.

- **Location fallback.** ADR 0020 says `pathname` falls back to `"<unknown>"`
  and `lineno` to `0` when location metadata is absent. The fallback applies
  only when the key is missing. Native records always carry the key, with `""`
  and `0`, so the fallback never applies to them. The picologging translator
  must treat both values as unknown (decision 4).
- **Thread identity.** ADR 0020 states that a field absent from the capture
  contract cannot silently inherit a worker's identity. The stdlib constructor
  records the current thread and process, and `_populate_thread_info()`
  overwrites those values only when metadata is present. Native records always
  carry a thread identifier, so the gap affects hand-built dictionaries, but
  the stdlib path does inherit the worker's identity.
- **Related documentation.** The users' guide says `pathname` and `funcName`
  "keep default values, because femtologging does not capture them". Calls
  through the module-level functions do populate `pathname`, as ADR 0015 also
  records, so that statement is stale for that path. This RFC does not change
  the guide.

## Goals and non-goals

- Goals:
  - An explicit adapter for picologging `Handler` instances, selected by the
    caller and never detected from an `emit()` method (PA-1).
  - Picologging stays optional. Importing femtologging and using the stdlib
    adapter work without it (PA-2).
  - One `handle()` call for each record that passes the wrapped handler's level,
    with no direct `emit()` call and no adapter-owned handler lock (PA-3).
  - A field matrix in which every value is captured, derived or explicitly
    unknown (PA-4).
  - Exclusive ownership, with duplicate wrapping rejected and unsupported
    formatters rejected before native formatting (PA-5, PA-6).
  - Release evidence from real picologging 0.9.3 handlers and formatters, with
    unsupported combinations reported rather than counted as passing (PA-7).
- Non-goals:
  - Shared picologging handlers across dispatch shards, or a serializer around
    a native handler mutex.
  - A synchronous mode, or any change to shared dispatch, queues or worker
    pools.
  - Converting a picologging record to a stdlib record, or copying an attribute
    dictionary between record types.
  - Raw `args`, live exception objects or tracebacks, and full equivalence with
    picologging's `LogRecord`.
  - Configuration-file or `dictConfig()` construction of the adapter. ADR 0019
    and [RFC 0007][rfc0007] govern any such route.
  - Upstream changes to picologging, and any claim about arbitrary custom
    formatter code.

## Proposed design

### Module layout and optional boundary

- Add `femtologging/picologging_adapter.py`, containing
  `PicologgingHandlerAdapter`, its ownership registry and private helpers.
  [`femtologging/adapter.py`][adapter] keeps `StdlibHandlerAdapter` unchanged.
  Neither module imports picologging at import time.
- Picologging is imported only inside `_require_picologging()`, which the
  constructor calls first. When the package is absent, the constructor raises
  `ImportError` naming the proposed extra, `femtologging[picologging]`.
- `pyproject.toml` gains an optional-dependency extra. The range is bounded at
  both ends, so a new picologging release changes behaviour only through a
  deliberate bump backed by a baseline run:

```toml
[project.optional-dependencies]
picologging = ["picologging>=0.9.3,<0.10"]
```

- The adapter is not re-exported from [`femtologging/__init__.py`][init] in the
  initial scope (decision 1).
- Type checking must not need picologging installed. A new stub,
  `femtologging/picologging_adapter.pyi`, declares a structural `Protocol` for
  the handler surface. The attribute and method names in that protocol (`level`,
  `handle`, `flush` and `close`) are unverified against picologging 0.9.3 and
  are a boundary-test obligation.

```python
import typing as typ

from femtologging._adapter_record import FemtoRecord


class PicologgingHandler(typ.Protocol):
    """Surface of a picologging ``Handler`` that the adapter uses."""

    level: int

    def handle(self, record: object) -> object: ...
    def flush(self) -> object: ...
    def close(self) -> object: ...


class PicologgingHandlerAdapter:
    """Wrap one picologging handler for exclusive use by one logger."""

    def __init__(self, handler: PicologgingHandler) -> None: ...

    @staticmethod
    def handle(_logger: str, _level: str, _message: str) -> None: ...

    def handle_record(self, record: FemtoRecord) -> None: ...
    def flush(self) -> None: ...
    def close(self) -> None: ...
```

### Construction and ownership

The constructor runs these steps in order, so a failed construction leaves no
claim behind:

1. Import picologging, or raise `ImportError`.
2. Check `isinstance(handler, picologging.Handler)`, or raise `TypeError` in the
   same style as the stdlib adapter.
3. Check the formatter against the rule in the formatter boundary section, or
   raise `ValueError`.
4. Under a module-level `threading.Lock`, record `id(handler)` in a claim
   registry. An identifier already present raises `ValueError`.

The registry holds the adapter, and the adapter holds the handler, so an
identifier cannot be reused while its claim is live. `close()` releases the
claim after it has closed the wrapped handler.

### Record translation

`handle_record()` runs these steps for each record the native route delivers:

1. If the adapter is closed, raise `RuntimeError`.
2. Build the picologging `LogRecord` with `_make_picologging_record()`.
3. Read `handler.level` on this call, and return unless
   `record.levelno >= level`.
4. Recheck the formatter, then call `handle(log_record)` once.

The level mapping is shared with the stdlib adapter:

| femtologging `levelno` | femtologging `level` | Picologging `levelno` | Picologging `levelname` |
| ---------------------- | -------------------- | --------------------- | ----------------------- |
| 0                      | `TRACE`              | 5                     | `TRACE`                 |
| 1                      | `DEBUG`              | 10                    | `DEBUG`                 |
| 2                      | `INFO`               | 20                    | `INFO`                  |
| 3                      | `WARN`               | 30                    | `WARNING`               |
| 4                      | `ERROR`              | 40                    | `ERROR`                 |
| 5                      | `CRITICAL`           | 50                    | `CRITICAL`              |

_Table 1: Level mapping. Unresolved levels map to `WARNING`, as in the stdlib
adapter. Whether picologging 0.9.3 accepts level 5 and the `TRACE` name is
unverified._

`_make_picologging_record()` sits beside `_make_log_record()`. It reuses the
numeric mapping and the rendered-text helpers, but it writes its own field
assignments (see the reuse boundary).

### Field matrix

Each value has one of four statuses: **Captured** (copied from the record),
**Derived** (computed from captured data), **Unknown** (an explicit empty
value) or **Pending** (depends on RFC 0005). The reference attribute set is
CPython 3.12's `LogRecord` [^3]. The 0.9.3 subset and its constructor defaults
are unverified.

| Picologging attribute      | Source in femtologging record       | Status   | Rule                                                              |
| -------------------------- | ----------------------------------- | -------- | ----------------------------------------------------------------- |
| `name`                     | `logger`                            | Captured | `femtologging` when absent, as the stdlib adapter does            |
| `levelno`, `levelname`     | `levelno`, `level`                  | Derived  | Table 1                                                           |
| `msg`                      | `message`                           | Captured | Final text; `args` stays `()`                                     |
| `args`                     | none                                | Derived  | Always empty; raw arguments are out of scope                      |
| `pathname`, `filename`     | `metadata.filename`                 | Pending  | Empty is Unknown                                                  |
| `module`                   | none                                | Pending  | Filename-derived, not `module_path`                               |
| `lineno`                   | `metadata.line_number`              | Pending  | `0` is Unknown                                                    |
| `funcName`                 | none                                | Pending  | Empty is Unknown                                                  |
| `created`                  | `metadata.timestamp`                | Captured | Worker time only for hand-built records, then Derived             |
| `msecs`, `relativeCreated` | `created`                           | Derived  | Same formulas as the stdlib adapter                               |
| `thread`, `threadName`     | `metadata.thread_id`, `thread_name` | Captured | Absent values are Unknown, never the worker thread                |
| `process`, `processName`   | none                                | Unknown  | Constructor defaults must be checked before use                   |
| `exc_info`                 | `exc_info`                          | Derived  | Set to `None`; no live traceback                                  |
| `exc_text`                 | `exc_info`                          | Derived  | Rendered by `_format_exc_text()`                                  |
| `stack_info`               | `stack_info`                        | Derived  | Rendered by `_format_stack_text()`                                |
| Key-values                 | `metadata.key_values`               | Captured | Visible only if the native record accepts attributes (decision 5) |

_Table 2: Field matrix for picologging records._

For each record, the Pending rows need from RFC 0005 the values of `pathname`,
`filename`, `module`, `lineno` and `funcName`, with an explicit unknown value
where capture produced none; a capture state separating disabled, unavailable
and captured; and the list of truncated fields. The adapter depends on those
fields and states, not on how [draft RFC 0005][rfc0005] names them under its
`call_site` key. Capture is a per-logger opt-in and is disabled by default, so
Unknown values are the common case, not an error. The picologging constructor's
derivation of `module` from `pathname` is unverified.

### Threading, ownership and locking

- Invocation stays on the shared dispatch worker assigned to the logger, inside
  the captured `contextvars` context, as the users' guide describes for Python
  handlers. Thread-local state and synchronous delivery are not provided.
- The wrapped handler must belong exclusively to one adapter on one logger. The
  handler must not be called directly, reached through picologging's own
  loggers, or wrapped by a second adapter while attached. Picologging's own
  logger calls handlers inline and checks their levels [^4], so a handler also
  attached to a picologging logger runs on the caller's thread. Shared
  picologging handlers are rejected in the initial scope.
- The reason is the native lock. ADR 0020 records that picologging 0.9.3 waits
  for its handler mutex without releasing the GIL. If `emit()` releases the
  GIL, a second entrant can hold the GIL while it waits for that mutex, and the
  first entrant cannot finish. The native mutex therefore cannot make sharing
  across dispatch shards ([ADR 0007][adr0007]) safe [^1].
- No adapter lock is held while `handle()` runs. The adapter keeps an in-flight
  count under a `threading.Condition`, incrementing it before the call and
  decrementing it after. This is lifecycle accounting, not a handler lock.
- `close()` sets the closed flag, waits for the in-flight count to reach zero,
  closes the wrapped handler, and releases the claim. Calling `close()` from
  the thread currently inside this adapter's `handle()` raises `RuntimeError`,
  because the wait would never finish.
- Handler code that calls `add_handler()`, `remove_handler()` or
  `flush_handlers()` from inside `handle()` can wait on the barrier its own
  worker is blocking. The two-second flush deadline bounds that wait. Such
  calls are unsupported, and tests check only that the bound holds.

### Formatter boundary

Before native formatting, the adapter inspects the wrapped handler's formatter.
It rejects a format string that references `asctime` without a `datefmt`,
because picologging 0.9.3's native `asctime` branch without an explicit date
format is unsafe [^5]. The check fails closed: a formatter whose format string
or date format cannot be read is also rejected. The accessor names for those
values are unverified and must be confirmed against the 0.9.3 formatter source
before implementation. Whether a handler without a formatter uses a default
that references `asctime` is also unverified.

The check also runs before each `handle()` call (decision 3), so a formatter
replaced after attachment cannot reach native formatting unchecked. The
rejection message names the rule and does not quote the format string, as
[RFC 0002][rfc0002] does for layout errors.

### Reuse boundary

- Reuse `FemtoRecord`, `_stdlib_levelno()`, `_format_exc_text()`,
  `_format_stack_text()` and the key-value collision rule. Extract shared
  derivation only where both constructors need it.
- Do not copy an attribute dictionary between record types. Keep dispatch on
  the existing Python handler route and shared shards, with no new queue or
  worker pool.
- Leave `StdlibHandlerAdapter` unchanged, except for any change that decision 4
  approves separately.

## Requirements traceability

| Requirement              | Satisfied by                                                                               |
| ------------------------ | ------------------------------------------------------------------------------------------ |
| PA-1 explicit selection  | `PicologgingHandlerAdapter` constructed by the caller; no `emit()` detection               |
| PA-2 optional dependency | `_require_picologging()`, the proposed extra, and the structural `Protocol` stub           |
| PA-3 one handle path     | Level gate, then one `handle()` call; no `emit()` call; no adapter lock across `handle()`  |
| PA-4 field matrix        | Table 2; explicit Unknown values; no worker identity inherited                             |
| PA-5 exclusive ownership | Claim registry, closed-state check, quiescent `close()`, documented direct-use restriction |
| PA-6 formatter boundary  | Construction check and per-record recheck before native formatting                         |
| PA-7 evidence            | Verification obligations below, run against real 0.9.3 objects                             |
| PA-8 reuse               | Shared derivation, no second queue, no record conversion                                   |

_Table 3: ADR 0020 obligations and the design elements that meet them._

## Verification obligations

These are release gates for the implementation, not results claimed here.

- **VO-1, real handlers:** boundary tests subclass the real picologging 0.9.3
  `Handler` and use real formatters. They run through a separate entry point
  that reuses the baseline runner's interpreter selection. An emit-only double
  is not evidence, and the tests stay out of ordinary `pytest` runs.
- **VO-2, level gate and single path:** a real handler that overrides `emit()`
  counts its calls. Records below its level are not emitted, and a level set
  after attachment applies to the next record.
- **VO-3, field matrix:** a real formatter renders the fields of Table 2.
  Records without location show the Unknown values, and a record made on one
  thread reports that thread, not the worker.
- **VO-4, call-site provenance:** the RFC 0005 cases rendered through a real
  formatter. This obligation blocks release until RFC 0005 ships.
- **VO-5, formatter rejection:** `asctime` without `datefmt` is rejected at
  construction and before each call, and the native formatter is never reached.
  A Python subclass of the real handler counts its entries, which shows this
  without running the unsafe branch. An explicit `datefmt` formats normally,
  and a formatter replaced after attachment is rejected on the next record.
- **VO-6, ownership:** duplicate wrapping raises, `close()` releases the claim,
  and a closed adapter raises on delivery. A two-logger test is required only
  if decision 2 adds an attachment hook.
- **VO-7, concurrency:** several producer threads log through one logger with
  one adapter. Every eligible record is emitted before the pytest timeout, and
  a second adapter for the same handler is rejected.
- **VO-8, failure containment:** a handler that raises on alternate records
  reports each failure, and later records are still delivered.
- **VO-9, orderly flush and close:** `flush_handlers()`, `remove_handler()` and
  `close()` deliver every record queued before removal. `close()` waits for an
  in-flight call and raises when called from inside `handle()`.
- **VO-10, interpreter matrix:** each CPython minor version, picologging version
  and build type is reported as passed, failed or unsupported, with a reason.
  Only the pinned CPython 3.12 line with picologging 0.9.3 can pass in the
  initial scope. Free-threaded and other combinations stay unsupported until a
  probe shows otherwise.
- **VO-11, stdlib regression:** the existing `tests/test_stdlib_adapter*.py`
  files pass unchanged, except where decision 4 changes them.

The repository gates, `make lint`, `make typecheck` and `make test`, apply to
the implementation as usual. The picologging runner is an additional gate, and
the implementation task defines its entry point.

## Compatibility and migration

- No existing behaviour changes. `StdlibHandlerAdapter`, native handlers,
  configuration and the default install stay as they are. Picologging is not in
  the default dependency set.
- Adopters install the extra, then wrap each handler instance they already own:

```python
from femtologging import get_logger
from femtologging.picologging_adapter import PicologgingHandlerAdapter

# `existing_handler` is a picologging Handler the application already owns.
logger = get_logger("audit")
logger.add_handler(PicologgingHandlerAdapter(existing_handler))
```

- Handlers that override `emit()` are expected to keep working, because the
  adapter calls the picologging `handle()` path, which invokes `emit()` [^1].
  The boundary tests decide that expectation, and this RFC does not promise it.
- The limits are: no `args` and no raw exception objects; `funcName` and
  call-site fields only after RFC 0005 ships; formatters that use `asctime`
  without `datefmt` are rejected; shared handlers are rejected; there is no
  synchronous mode, and no `threading.local` or UI-thread affinity. A handler
  that buffers must offer `flush()`. The adapter is a bridge, not a complete
  compatibility layer.
- Documentation changes follow the release. Section 4 of the
  [picologging migration guide][migration], which says a subclass must be
  restated against the standard library, gains the new route. The
  [users' guide][stdlib-guide] gains a picologging subsection. Examples enter
  the documentation harness only when the feature ships.

## Implementation dependencies

The accepted RFC becomes a phase 3 workstream with the outcomes below. No task
numbers are allocated here, and ADR 0020 requires each outcome to be reviewable
on its own.

| Workstream            | Outcome                                                                                                       | Depends on                                           |
| --------------------- | ------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| Shared derivation     | Level, timestamp, thread and rendered-text helpers used by both constructors; existing stdlib tests unchanged | None                                                 |
| Formatter boundary    | Construction and per-record check, with the real-handler rejection test                                       | Confirmation of the 0.9.3 formatter accessors        |
| Optional adapter      | `picologging_adapter` module, lazy import, claim registry, stub and extra                                     | Shared derivation, formatter boundary                |
| Lifecycle             | In-flight accounting, quiescent `close()`, flush forwarding                                                   | Optional adapter                                     |
| Caller location       | Pending rows of Table 2                                                                                       | ADR 0015 and RFC 0005 acceptance and implementation  |
| Attachment claim hook | Only if decision 2 selects it: a narrow change to `add_handler()`                                             | Optional adapter, reviewed as a separate Rust change |
| Boundary evidence     | Real-handler runner, interpreter report and VO-1 to VO-11                                                     | Optional adapter, lifecycle, caller location         |
| Migration guidance    | Migration guide section 4, users' guide subsection, release notes                                             | Boundary evidence                                    |

_Table 4: Proposed workstreams and their dependencies._

The adapter can be built and tested before caller location is complete, but it
is not released until that workstream is done, as ADR 0020 requires.

## Alternatives considered

- **Advertise `StdlibHandlerAdapter` for picologging handlers.** Rejected by ADR
  0020. Its type check and output record target the stdlib, and the native
  formatter does not accept a stdlib record.
- **Detect any object with an `emit(record)` method.** Rejected. The method name
  identifies neither the record type nor the filter, lock and lifecycle policy.
- **Convert between record types by copying attributes.** Rejected. It copies
  whole dictionaries across two record types whose field sets differ.
- **Invoke picologging handlers synchronously.** Rejected. It changes shared
  dispatch, caller latency and failure reporting rather than adapting the
  existing boundary.
- **Serialize a shared picologging handler with a lock.** Deferred. A
  serializer must release the GIL while it waits and must cover every entry
  route, and the current evidence does not show that it can. The rejection
  stands until it does.
- **Rely on the native mutex for sharing.** Rejected for the GIL reason above.
- **Keep the status quo.** Rejected as the long-term scope. It remains the
  behaviour until release, and every picologging handler needs a rewrite until
  then.
- **Ship without documenting the field gaps.** Rejected. Formatter success on a
  small example would hide the location and provenance gaps.

## Outstanding decisions

Reviewers must decide the following.

1. **Import location.** Expose the adapter only from
   `femtologging.picologging_adapter`, or also from the package root.
   Recommendation: the submodule only. The package root then never names
   picologging, and the optional boundary stays visible at the call site.
   Revisit once the adapter has a release history.
2. **Ownership enforcement scope.** The registry sees wrapping, but not
   `add_handler()`, so attachment to a second logger, or direct use, is
   invisible to the adapter. Recommendation: keep the registry and the
   documented restriction for the initial release. If maintainers want
   enforcement at attachment, file it as a separate, reviewed Rust change to
   `add_handler()`, because that change alters the shared route.
3. **Formatter recheck timing.** An attach-time check misses changes the owner
   makes later. Recommendation: recheck before each `handle()` as well as at
   attachment, and measure the cost under the benchmark gates. This depends on
   confirming the 0.9.3 accessors first.
4. **Unknown-value policy.** Native records arrive with `""` and `0`, and the
   stdlib constructor inherits the worker's thread and process. Recommendation:
   the picologging translator maps empty location to Unknown and never inherits
   worker identity. Apply the same rule to the stdlib adapter in a separate
   change, so both adapters match and that change is reviewed on its own.
5. **Structured fields on native records.** If the 0.9.3 `LogRecord` rejects
   attribute assignment, `%(field)s` cannot reach the key-values.
   Recommendation: probe this first. If assignment fails, document key-values
   as invisible to picologging formatters, and do not copy them into a
   dictionary or reach them through a private attribute.

None of these decisions changes the scope that ADR 0020 accepted.

## Recommendation

Accept this RFC once ADR 0015 and RFC 0005 are accepted. Start with the shared
derivation and the formatter boundary test, neither of which depends on caller
location. Release the adapter only with the real-handler evidence, the stated
limits and the Unknown values in Table 2. Describe it as a bridge for
picologging handlers that override `emit()` and need no shared ownership, not
as full compatibility.

[adr0007]: ../adrs/adr-0007-bounded-logger-cardinality-and-shared-dispatch.md
[adr0015]: ../adrs/adr-0015-python-call-site-fields.md
[adr0019]: ../adrs/adr-0019-configurable-third-party-handlers.md
[adr0020]: ../adrs/adr-0020-foreign-handler-compatibility.md
[rfc0002]: rfc-0002-explicit-brace-record-layouts.md
[rfc0005]: rfc-0005-python-call-site-fields.md
[rfc0007]: rfc-0007-configurable-third-party-handlers.md
[adapter]: ../../femtologging/adapter.py
[record]: ../../femtologging/_adapter_record.py
[init]: ../../femtologging/__init__.py
[py-format]: ../../rust_extension/src/formatter/python.rs
[log-record]: ../../rust_extension/src/log_record.rs
[convenience]: ../../rust_extension/src/convenience_functions.rs
[conv-methods]: ../../rust_extension/src/logger/convenience_methods.rs
[py-handler]: ../../rust_extension/src/logger/py_handler/mod.rs
[pyproject]: ../../pyproject.toml
[bench-pyproject]: ../../benchmarks/pyproject.toml
[baseline]: ../../tests/picologging_baseline.py
[baseline-support]: ../../tests/picologging_baseline_support.py
[guide]: ../users-guide.md#write-a-custom-handler-in-python
[stdlib-guide]: ../users-guide.md#reuse-standard-library-handlers
[migration]: ../picologging-migration-guide.md#4-rewrite-custom-handlers

[^1]: [picologging 0.9.3 handler source](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/handler.cxx)
[^2]: [CPython 3.12 logging reference, handler objects](https://docs.python.org/3.12/library/logging.html#handler-objects)
[^3]: [CPython 3.12 logging reference, LogRecord objects](https://docs.python.org/3.12/library/logging.html#logrecord-objects)
[^4]: [picologging 0.9.3 logger source](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx)
[^5]: [picologging 0.9.3 formatter source](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/formatter.cxx)
