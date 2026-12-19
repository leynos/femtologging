# RFC 0005: Python call-site fields

## Preamble

- **RFC number:** 0005
- **Status:** Accepted — 2026-12-17
- **Created:** 2026-12-10
- **Tracking issue:** [#728][issue728]
- **Decision records:** [ADR 0015][adr0015] (accepted 2026-12-10), building on
  [ADR 0012][adr0012] (accepted 2026-12-10) and constraining ADR 0020
  ([issue #733][issue733]).
- **Related RFCs:** RFC 0002 ([issue #730][issue730]) and RFC 0003
  ([issue #731][issue731]).

## Summary

Make the Python caller's location (`pathname`, `filename`, `module`, `lineno`
and `funcName`) a per-logger opt-in, off by default. When the originating
logger has opted in, the producer reads the caller's frame once, on the calling
thread, before enqueue and before any filter that inspects traceback data. It
stores an owned, bounded `CallSite` on the record. Native layouts,
`record_to_dict`, the filter view and `StdlibHandlerAdapter` all read that
value unchanged.

Module-level convenience calls therefore stop reporting a location unless their
target logger opts in. ADR 0015 accepted this as an intentional, observable
change. This RFC fixes the contracts that ADR left open: frame depth,
out-of-range `stacklevel`, Unicode truncation, frame-access failures and
reserved keys. It makes no production change. It was accepted on 2026-12-17
with decisions 1 to 4 resolved as recorded below, and
[roadmap §3.7](../roadmap.md#37-python-call-site-fields) tracks the
implementation.

## Problem

Module-level calls capture a location implicitly. Direct logger calls capture
none. No entry point accepts `stacklevel`, and `funcName` is never populated
for Python callers.[^1] Applications that format or filter on location
therefore have no single rule for which call reports which frame, or what
bounds apply.

Picologging 0.9.3 also builds source fields on the producer, but its source
does not establish that its public API honours CPython's `stacklevel`.[^2] This
RFC follows CPython's `findCaller` model where the envelope allows, and records
each divergence under [Divergences from CPython](#divergences-from-cpython).

## Current state

Paths are relative to `rust_extension/src/` unless stated. Each item was
checked against the snapshot at `6cb1ab63`.

- Module functions `debug`, `info`, `warn` and `error` are generated in
  [`convenience_functions.rs`][conv]. `log_at_level` checks the level gate,
  then calls `capture_python_caller(py, 0)` at line 100. Depth `0` is correct,
  because a `#[pyfunction]` adds no Python frame. The read takes `co_filename`,
  `f_lineno` and `f_globals['__name__']` without bounds. It never reads
  `co_name`.
- `log`, `debug`, `info`, `warning`, `error`, `critical` and `exception` are
  methods on `FemtoLogger` in [`convenience_methods.rs`][convm]. `py_log` sets
  no source fields and reads no frame, so `filename` stays `""` and
  `line_number` stays `0`.
- Capture runs in `log_record_with_capture` in [`producer/mod.rs`][producer].
  `apply_filters_with_capture` runs the leading filters, then the capture
  closure. `inspects_traceback()` defaults to `true` in
  [`filters/mod.rs`][filters]. Only `LevelFilter` and `NameFilter` opt out.
- `RecordMetadata` in [`log_record.rs`][logrec] holds `module_path`, `filename`
  and `line_number`, among other fields. `FemtoLogRecord` has no call-site
  field.
- `record_to_dict` in [`formatter/python.rs`][pyfmt] writes `module_path`,
  `filename` and `line_number` under `metadata`. The filter view in
  [`record_view.rs`][view] writes `pathname`, `filename`, `module` (taken from
  `module_path`) and `lineno`, but no `funcName`.
- `_make_log_record` in [`_adapter_record.py`][adaptrec] passes `filename` and
  `line_number` as `pathname` and `lineno`, sets `args=()`, and sets no `func`.
- The Rust macros, `log_compat` and `tracing_compat` take their location from
  Rust metadata and read no Python frame.
- [`frames/caller.rs`][caller] provides `caller_frame`. It reads
  `sys._getframe(0)`, maps the interpreter's shallow-stack `ValueError` to
  `None`, and returns any other error. [`frames.rs`][frames] records a lost
  frame for such an error.
- [`limits.rs`][limits] defines `CaptureLimits`: 64 frames, 512 bytes per
  filename, 256 bytes per function name, and a 256 KiB aggregate per capture.
  The truncation marker is `"..."`.
- [`reserved.rs`][reserved] already reserves `pathname`, `filename`, `module`,
  `lineno` and `funcName`, and also `module_path` and `line_number`.
- The [stub][stub] exposes `propagate` and `set_propagate` on `FemtoLogger`,
  with no call-site member. The logger allow-list in [`config.py`][config]
  accepts `level`, `handlers`, `propagate` and `filters`. No `stacklevel`
  exists in the extension or the stub.
- The [users' guide][ug] states that calling-module details are not captured
  for Python callers.

### Discrepancies with ADR 0015

The original ADR 0015 observations were captured before the message
interpolation work and differ from the snapshot in the points below. ADR 0015
records the corrections in its baseline reconciliation and 2026-12-17 addendum,
and this RFC follows the corrected record.

- **Frame depth.** `log_at_level` calls `capture_python_caller(py, 0)` after
  the logger gates. Depth `0` is the Python caller because a `#[pyfunction]`
  adds no Python frame.
- **Entry points.** The module path checks the logger gates before capturing
  and dispatches through `py_log_with_boundary`; `log_with_explicit_metadata`
  no longer exists.
- **ADR 0012 status.** [ADR 0012][adr0012] was accepted in full on 2026-12-10.
  Its message-interpolation half is implemented in roadmap task 3.5.1; its
  record-layout, configuration-wiring and network-handler parts remain
  unimplemented under tasks 3.5.3 to 3.5.9.
- **ADR 0015 status.** [ADR 0015][adr0015] was accepted on 2026-12-10, and its
  addendum records the acceptance of this RFC and the baseline corrections.
- **`module`.** The filter view took `module` from `module_path`, while the
  stdlib path derives it from `pathname`. Accepted decision 4 removes the
  `__name__` read, so Python-origin `module_path` is empty and the
  filename-derived call-site `module` serves every projection.
- **Unknown values.** The foreign-handler compatibility assessment for
  [issue #733][issue733] assumed `_make_log_record` falls back to `<unknown>`
  and `0`; femtologging always sends `""` and `0`, so that fallback never
  applies. The design maps an empty captured `filename` to `"<unknown>"`,
  making the documented fallback real.
- **Benchmark gates.** Section 11.1 of the [benchmark design][bench] sets a 3%
  gate for the disabled hot path, while ADR 0015 sets 5%. Both apply: the
  stricter 3% disabled-hot-path gate governs capture-disabled literal calls,
  and the ADR's 5% ceiling is not a relaxation.

## Goals and non-goals

- Goals:
  - A per-logger, disabled-by-default opt-in for the five fields (CS-1).
  - One caller-selection contract with a bounded `stacklevel` (CS-2).
  - Owned call-site data on the existing record, layout, dictionary and adapter
    paths, with final messages and empty `args` unchanged (CS-3, CS-4).
  - Capture before enqueue, with no lock held during Python access, and no frame
    access when disabled or rejected (CS-5).
  - Explicit ceilings and observable truncation (CS-6, CS-7).
  - Release gates on the ADR 0015 performance envelope (CS-8).
- Non-goals:
  - Raw `args` identity, deferred interpolation or mutable message objects.
  - Locals, globals mappings, source-file reads or source-line lookup.
  - Automatic skipping of wrapper frames; `stacklevel` selects the depth.
  - C-API or private CPython frame-layout shortcuts in the first implementation.
  - Wire-format expansion of socket or HTTP payloads, or sanitizing of paths.

## Proposed design

### Opt-in policy

`FemtoLogger` gains a field beside `disabled` in [`logger/mod.rs`][logmod]:
`captures_call_site: AtomicBool`, default `false`. The flag is never inherited
from the parent, and a parent's flag never changes a child's capture. Each
surface sets it as follows:

- Python: `FemtoLogger.set_call_site(enabled: bool) -> None`, with a read-only
  `call_site` property, mirroring `set_propagate` and `propagate`.
- Rust: `LoggerConfigBuilder::with_call_site(bool)`, a `const` `#[must_use]`
  setter like `with_propagate`, applied through the same runtime-mutation path.
- `dictConfig()`: a boolean `call_site` key under `loggers.<name>` and `root`,
  validated as `propagate` is.
- `fileConfig()`: a `call_site` option under `[logger_ID]` and `[logger_root]`,
  accepting the tokens that `propagate` accepts. It joins the logger options
  validated in step 6 of RFC 0003.

Module-level functions consult the logger named by `name`, which is root when
omitted. The originating logger decides once, and parent propagation forwards
the record without recapturing it. The stub gains the members below, and every
Python logging entry point gains a keyword-only `stacklevel: int = 1`:

```python
class FemtoLogger:
    def set_call_site(self, enabled: bool) -> None: ...
    @property
    def call_site(self) -> bool: ...


def info(
    message: object,
    /,
    *args: object,
    message_style: typ.Literal["%", "{"] = "%",
    name: str | None = None,
    stacklevel: int = 1,
) -> str | None: ...
```

### Owned call-site record

The record owns one value that describes the outcome of capture. The five
source fields are the projection of the `Captured` case:

```rust
/// Source location of a Python caller, owned by one record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSite {
    /// Caller's `co_filename`, possibly a bounded prefix.
    pathname: BoundedText,
    /// Basename of the caller's `co_filename`, derived independently of the
    /// bounded `pathname`.
    filename: BoundedText,
    /// Original basename without its final extension, as `LogRecord.module`.
    module: BoundedText,
    /// Caller's `co_name`, when present.
    func_name: Option<BoundedText>,
    /// `f_lineno` of the selected frame.
    lineno: u32,
}

/// Text retained from a source string, and whether it was cut short.
///
/// The text is shared rather than copied when another record field needs the
/// same bounded value, such as the metadata projection of `pathname`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundedText {
    text: Arc<str>,
    truncated: bool,
}

/// Call-site outcome carried by every record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CallSiteState {
    /// The originating logger did not opt in. No frame was read.
    #[default]
    Disabled,
    /// Capture ran, but no usable frame was found.
    Unavailable,
    /// Capture succeeded. Each field carries its own `truncated` flag.
    Captured(CallSite),
}
```

`FemtoLogRecord` gains `call_site: CallSiteState` and an accessor. The capture
closure sets it through the same route as the exception and stack payloads.
Rust-origin records stay `Disabled`, and their `RecordMetadata` values remain
the fallback for every projection. `RecordMetadata.filename` and `line_number`
stay for serializers, and one function writes them from `CallSite` for
Python-origin records, so the call site has a single writer. To avoid a second
retained copy, `RecordMetadata.filename` changes from `String` to `Arc<str>`:
the writer stores a clone of the `Arc<str>` behind `CallSite.pathname` (Rust
origin converts its `String` with `Arc::from`). The metadata projection and the
call-site ledger share one pathname allocation, and serializers read it through
`Deref<Target = str>`.

### Caller selection and `stacklevel`

`stacklevel` counts Python frames only, because the extension contributes none.
`1` selects the direct caller:

```rust
/// Caller depth requested by a Python entry point; `1` is the direct caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StackLevel(u8);

/// Largest accepted `stacklevel`, equal to the inspected-frame ceiling.
pub(crate) const MAX_STACKLEVEL: u8 = 64;

/// A call-site request that cannot be honoured.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CallSiteError {
    #[error("stacklevel must be between 1 and 64, got {value}")]
    StackLevelOutOfRange { value: i64 },
}
```

- Validation runs before the level gate, like `message_style`. An out-of-range
  value raises `ValueError` even when the logger is disabled. Validation reads
  no frame.
- A valid value deeper than the stack yields `Unavailable`. It does not raise,
  and it does not report the outermost frame.
- With capture disabled, `stacklevel` is validated and then ignored, without a
  warning.

### Frame depth per entry point

Depth is measured from the Python frame that invoked the entry point. Rust
frames and C calls add no Python frame. V-1 must confirm every row.

| Entry point                                                 | Frame read at `stacklevel=1`             | Status                              |
| ----------------------------------------------------------- | ---------------------------------------- | ----------------------------------- |
| `FemtoLogger.log`                                           | `sys._getframe(0)`, the caller           | Expected; V-1 confirms              |
| `FemtoLogger.debug`, `info`, `warning`, `error`, `critical` | `sys._getframe(0)`, the caller           | Expected; V-1 confirms              |
| `FemtoLogger.exception`                                     | `sys._getframe(0)`, the caller           | Expected; V-1 confirms              |
| Module `debug`, `info`, `warn`, `error`                     | `sys._getframe(0)`, the caller           | Confirmed by source comment; V-1    |
| Calls made through C (`map`, `functools`)                   | The Python frame that invoked the C call | Expected; V-1 confirms              |
| Femtologging Python wrappers                                | None found in the snapshot               | Any future wrapper must be declared |
| Rust macros, `log_compat`, `tracing_compat`                 | No frame                                 | Not applicable                      |

_Table 1: Expected frame depth for each entry point._

A user-written wrapper is an ordinary frame and is counted, so `stacklevel=2`
selects the wrapper's caller. Frame reads are synchronous with the call, so no
Rust closure introduces a Python frame.

### Walk and failure semantics

Capture runs on the calling thread, with the GIL held and the frame live:

1. Validate `stacklevel`.
2. Pass the level and disabled gates and the leading filters that do not
   inspect traceback data. No frame has been read yet.
3. Call `caller_frame` (depth `0`), reusing its shallow-stack classification.
4. Follow `f_back` for `stacklevel - 1` hops. Each hop is one inspected frame,
   so a call inspects at most 64 frames.
5. Read `co_filename`, `co_name` and `f_lineno`, and charge each retained string
   to the call-site ledger.

Failure classes:

- A shallow stack, a walk past the outermost frame, or a missing or non-integer
  `f_lineno` gives `Unavailable`. The record is still logged.
- An ordinary `Exception` from frame access, including one raised by an audit
  hook, gives `Unavailable` and a lost-frame record, as `collect_stack_frames`
  does. The hook's error is never read as "nothing to capture".
- A `BaseException` that is not an `Exception` (`KeyboardInterrupt`,
  `SystemExit`, `GeneratorExit`) propagates to the caller before admission.
  Accepted decision 2 records this.

### Bounds, truncation and accounting

| Field      | Source                                       | Ceiling in bytes, marker included |
| ---------- | -------------------------------------------- | --------------------------------- |
| `pathname` | `co_filename`, leading prefix                | 1024                              |
| `filename` | Basename of `co_filename`                    | 512                               |
| `module`   | Original basename without its last extension | 256                               |
| `funcName` | `co_name`                                    | 256                               |
| Total      | Sum of the four ceilings                     | 2048 (CS-6)                       |

_Table 2: Retained-byte ceilings for call-site strings._

- Truncation keeps the longest prefix that ends on a `char` boundary and fits in
  the ceiling less three bytes, then appends `TRUNCATION_SUFFIX`. The marker is
  counted, the result is valid UTF-8, and the `truncated` flag is set. The flag
  records that any part of the source string was omitted, whether by the scan
  window or by the byte ceiling.
- `filename` is the original basename of `co_filename`, matching
  `os.path.basename` on each platform within the bounded work below. On POSIX
  only `/` is a separator. On Windows a drive prefix (`X:`) or a UNC or device
  prefix (`\\server\share`, including `\\?\UNC\`) is removed before the suffix
  scan. Prefix resolution examines at most the first 4 KiB: a drive prefix ends
  after its colon, and a UNC or device prefix ends after the second separator
  following the leading pair (or following `\\?\UNC\` when present). When the
  whole `co_filename` is at most 4 KiB, the platform basename rule applies to
  the whole text without scan truncation. Otherwise the suffix window is the
  final at most 4 KiB of the text remaining after a resolved prefix, or of
  `co_filename` when no prefix was resolved. If that byte boundary starts
  inside a UTF-8 scalar, the window starts at the next complete scalar, so the
  window is valid UTF-8 and skipped bytes count as bytes before the window. The
  window is scanned backwards with `std::path::is_separator`. A trailing
  separator or empty remaining text yields an empty name; a separator in the
  window yields the text after the last separator without scan truncation. If
  no separator appears in the window, `filename` is the window's text and the
  result is marked scan-truncated when bytes before the window were omitted
  (remaining text longer than 4 KiB, including any bytes skipped to reach a
  complete scalar). Thus `C:foo.py` yields `foo.py`, `C:` or `C:\` yields an
  empty name, `\\server\share` and `\\server\share\` yield an empty name, and a
  complete short name such as `hello.py` or `<stdin>` has no separator and is
  not marked truncated by the scan. A UNC or device prefix whose terminator is
  not found in the first 4 KiB is ambiguous: no prefix is removed, and the
  final window is scanned by the same rule, so a long share name ending in a
  file separator yields the file name while a separator-free window yields its
  text marked scan-truncated. The at most 4 KiB prefix probe plus the at most 4
  KiB suffix window keep inspection bounded at 8 KiB per capture. Byte-ceiling
  truncation applies separately.
- `module` is derived from the untruncated basename candidate from the same
  prefix and window rule, not from the ceiling-truncated `filename`: it follows
  `os.path.splitext`, which skips leading dots, and the result is then
  truncated to its own 256-byte ceiling. Table-driven tests cover `<stdin>`,
  `.bashrc`, `...`, `a.tar.gz`, a Windows drive-relative name `C:foo.py` whose
  basename `foo.py` gives module `foo`, and `a.` followed by 600 `b`
  characters, whose module is `a` before truncation. The drive and UNC cases
  run on a Windows lane alongside the separator cases.
- Charging order is fixed: `pathname`, `filename`, `module`, `funcName`, then
  the traceback fields in their existing order.
- Call-site bytes use a separate `CallSiteBudget`, not `CaptureBudget`, so the
  exception and stack allowance does not shrink. Worst-case retained bytes per
  capture are 2048 plus the existing allowance. This is a sum, not a shared
  pool. The `Arc<str>` shared by `RecordMetadata.filename` is charged once as
  `pathname` and adds no second copy.
- Retained-byte bounds do not limit interpreter allocation or audit-hook run
  time.

### Capture seam and filter ordering

Call-site capture runs inside the closure that `apply_filters_with_capture`
invokes at the split point, before traceback capture and before enqueue. Because
`inspects_traceback()` defaults to `true`, a Python callback filter always
runs after capture and sees the call site. Only `LevelFilter` and `NameFilter`
can precede it, and neither reads the location. The module-level path must
route its read through this closure, rather than reading the frame before the
filter chain, so a record rejected by a leading filter pays no frame access.

### Projections

Each surface reads `CallSite` when the state is `Captured`. Otherwise it uses
the existing `RecordMetadata` values, so Rust-origin records render as they do
today.

| Surface                                     | Captured                                                             | Disabled or unavailable                         |
| ------------------------------------------- | -------------------------------------------------------------------- | ----------------------------------------------- |
| Native layouts (RFC 0002 `resolve_field`)   | The five fields                                                      | `""` for text fields and `0` for `lineno`       |
| `record_to_dict`                            | `metadata` as today, plus a `call_site` key                          | Same keys; `call_site.state` gives the case     |
| Filter view (`record_view.rs`)              | The five fields, with `module` from the call site                    | Empty strings and `0`                           |
| `_make_log_record` (`StdlibHandlerAdapter`) | All five fields, with `filename` and `module` preserved from capture | `pathname="<unknown>"`, `lineno=0`, `func=None` |

_Table 3: Source-field values by surface and capture state._

The `call_site` key carries `state` (`"disabled"`, `"unavailable"` or
`"captured"`) and a `truncated` list. `_make_log_record` passes `pathname`,
`lineno` and `func` to `logging.LogRecord`, then assigns `log_record.filename`
and `log_record.module` from the captured fields. CPython derives both from
`pathname`, so assigning them afterwards preserves the separately bounded
fields when a long directory path truncates `pathname` before the basename or a
basename exceeds its own ceiling. An empty captured `filename` maps both
`filename` and `module` to `"<unknown>"`, which makes the documented adapter
fallback real. Native layouts keep empty values, the existing convention.

### Reserved context keys

The five call-site names are already reserved, so `extra` rejects them as it
does today. The `call_site` key is added to `RESERVED_FEMTO_KEYS`, beside
`metadata`, so a structured field cannot shadow it in a Python handler payload.
That rejects a previously accepted `extra` key of the same name.

### Divergences from CPython

| Aspect                           | CPython 3.12 `findCaller`                  | Proposed                              | Reason                                         |
| -------------------------------- | ------------------------------------------ | ------------------------------------- | ---------------------------------------------- |
| `stacklevel` range               | No range check is documented               | 1 to 64, `ValueError` before the gate | Bounded work (CS-6)                            |
| Depth beyond the outermost frame | Walk stops and reports the outermost frame | `Unavailable`                         | Explicit unknown values, not a misleading site |
| Logging-internal frames          | Skipped by source file                     | No femtologging Python frames to skip | Native entry points                            |
| `pathname` length                | Whole `co_filename`                        | Prefix up to 1024 bytes, marked       | Bounded retention                              |
| Windows prefix longer than 4 KiB | Resolved without a bound                   | First-4-KiB probe, then window scan   | Bounded work (CS-6)                            |
| Surrogates in file names         | Preserved                                  | Replaced with U+FFFD, not marked      | Owned UTF-8 text                               |

_Table 4: Divergences from CPython's caller selection and source fields._

Lossy decoding is a divergence rather than a truncation, so it is not marked.

## Requirements traceability

| Requirement             | Satisfied by                                                                   |
| ----------------------- | ------------------------------------------------------------------------------ |
| CS-1 per-logger opt-in  | `captures_call_site`, `set_call_site`, `call_site` config keys, no inheritance |
| CS-2 caller selection   | Depth table, `StackLevel`, keyword-only `stacklevel`, `Unavailable` state      |
| CS-3 owned schema       | `CallSite`, `BoundedText`, `CallSiteState`, projections, `call_site` key       |
| CS-4 unchanged delivery | Final message kept, `args=()`, raw arguments excluded from the record          |
| CS-5 admission order    | Capture inside the deferred closure, gates before frame access, no locks held  |
| CS-6 bounds             | Ceilings table, 64-frame walk, 4 KiB prefix probe plus 4 KiB scan window       |
| CS-7 accounting         | `CallSiteBudget` separate from `CaptureBudget`, fixed charge order, sum rule   |
| CS-8 envelope           | Verification obligation V-4 and the benchmark protocol                         |

_Table 5: ADR 0015 requirements and the design elements that meet them._

## Verification obligations

These are release gates for the implementation. They are not results claimed
here.

- **V-1 (CS-1, CS-2, CS-5), frame boundaries.** Real Python fixtures must report
  the exact file, function and line for each depth-table row, for module
  functions, for user wrappers at `stacklevel` 1 to 3, and for calls through
  `map`. A probe on `sys._getframe` counts frame accesses and shows zero when
  the logger is disabled or a leading filter rejects. A deliberately off-by-one
  depth is the negative control. Run on every supported CPython lane.
- **V-2 (CS-3), projections.** A native layout and a wrapped stdlib formatter
  render matching fields after drain, including a directory path longer than
  the 1024-byte `pathname` ceiling (so `pathname` truncates before the
  basename) and a basename longer than the 512-byte `filename` ceiling. All
  five fields must match the captured `CallSite`; `filename` and `module` must
  not be re-derived from a truncated `pathname`. The empty-`filename` fallback
  is the one deliberate exception: native layouts keep empty values while
  `_make_log_record` maps `filename` and `module` to `"<unknown>"`; test both
  surfaces for that case. Propagation is exercised with differing parent
  settings, and a callback filter inspects the captured location.
- **V-3 (CS-4, CS-6, CS-7), bounds and lifetimes.** Generated Unicode and
  synthetic names (`<stdin>`, `<string>`, `<frozen ...>`) obey the ledger, and
  paths longer than the scan window are covered. Table-driven cases cover
  `hello.py` (a complete name with no separator and no truncation flag), `a.`
  followed by 600 `b` characters (module `a` before its own ceiling), a
  no-separator name between 512 bytes and 4 KiB (byte-ceiling truncation only),
  a no-separator `co_filename` longer than 4 KiB (scan-window truncation), and
  a multibyte UTF-8 name whose suffix window boundary splits a scalar (the
  window starts at the next complete scalar and is marked scan-truncated). A
  Windows lane covers the drive-relative name `C:foo.py` (basename `foo.py`),
  the drive-only names `C:` and `C:\` (empty basename), the UNC share names
  `\\server\share` and `\\server\share\` (empty basename), and a UNC share
  whose name exceeds 4 KiB before the file separator (the file name, from the
  final window) plus a separator-free over-4-KiB name (scan-truncated window
  text when no prefix resolves). A property test asserts that unique retained
  bytes never exceed 2048, and a pointer-identity check shows
  `RecordMetadata.filename` shares the `CallSite.pathname` allocation rather
  than copying it. Weak-reference probes on caller-local objects must see them
  collected while workers are stalled, queues reject records and shutdown drops
  pending records. Context propagation is excluded from the probe. A name that
  does not exist on disk must still be captured, which shows that no source
  read occurs. A seeded over-budget copy is the negative control.
- **V-4 (CS-8), performance.** The protocol below.

### Benchmark protocol

The ADR 0015 envelope is a release gate. Capture disabled: median and p99
caller latency may regress by at most 5%, for rejected and accepted literal
calls measured separately. For capture-disabled rejected literal calls, the
benchmark design's stricter 3% disabled-hot-path gate also applies and governs;
the 5% ceiling is not a relaxation. Capture enabled, direct caller: at most 1
microsecond added at the median and 3 microseconds at p99, against the
candidate with capture disabled. Drained throughput may fall by at most 10% for
the declared file or stream workload.

- Run on a controlled, dedicated host with a fixed frequency policy and no
  co-tenant load. Shared CI runners are not acceptance hosts.
- Compare against the pinned pre-feature revision, recorded when implementation
  starts, built with the same optimized profile, CPython and workload.
- Measure rejected and accepted literal calls, the enabled direct caller,
  traversal at 1, 8 and 64 inspected frames, unavailable frames, exceptions
  plus stack capture, and saturated queues. Report the non-direct cases as
  bounded worst cases, since the direct-caller ceiling does not cover them.
- Take at least ten paired, alternating runs after warm-up. Record raw samples
  and a 95% confidence interval for each delta. The upper bound must meet the
  threshold, and an inconclusive interval needs more runs.
- Report caller latency and drained throughput separately. Count dropped records
  and exclude them from throughput claims. A probe must confirm that the
  benchmark exercises the source-field path.
- Publish the build identity, runtime, host, sink, queue capacity, input
  distribution and drain policy. Picologging 0.9.3 and a recorded CPython with
  equivalent fields are context, not gates.

## Compatibility and migration

This is an intentional, observable change for pre-1.0 users:

- Module-level calls stop reporting `pathname`, `module`, `lineno` and
  `module_path` unless their target logger opts in. Direct calls gain no
  location by default.
- The `module_path` value for Python callers changes (Accepted decision 4).
- `RecordMetadata.filename` for Python callers shares the bounded 1024-byte
  `pathname` allocation with its marker, and socket and HTTP payloads carry the
  bounded value without a second retained copy. The field changes from `String`
  to `Arc<str>`; Rust-origin constructors convert with `Arc::from`.
- An `extra` key named `call_site` now raises `ValueError`.
- Serializer field sets are unchanged, and the additions (`stacklevel`,
  `set_call_site`, `call_site` and the configuration keys) are additive.

Release notes and the users' guide section on differences from the standard
library must describe the default change. After shipping, the picologging
migration guide's section on rebuilding record-dependent code should show the
opt-in through the documentation-example harness. The snapshot does not fix how
a Python caller obtains the root logger, so that example is chosen during the
configuration task and is added only once the feature ships.

## Implementation dependencies

The tasks below are in dependency order and were filed after this RFC was
accepted. Roadmap step [§3.7](../roadmap.md#37-python-call-site-fields) carries
tasks 3.7.1 to 3.7.7: task A is [#791][t1], task B is [#792][t2], task C is
[#793][t3], task D is [#794][t4], task E is [#795][t5], task F is [#796][t6]
and task G is [#797][t7].

| Task | Content under this RFC                                                              | Depends on |
| ---- | ----------------------------------------------------------------------------------- | ---------- |
| A    | Frame-boundary fixtures: V-1 fixtures, frame-access probe, depth table confirmation | —          |
| B    | Measurement harness: benchmark protocol, paired runs, raw samples, intervals        | —          |
| C    | Owned call-site ledger: `CallSite`, `BoundedText`, `CallSiteBudget`, walker         | A          |
| D    | Logger opt-in surfaces: `captures_call_site`, Python and Rust setters, keys         | C          |
| E    | Native and stdlib projections: layout fields, `record_to_dict`, views, adapter      | D          |
| F    | Configuration front ends: `dictConfig()`, `fileConfig()`, stub, reserved key        | D          |
| G    | Documentation and release evidence: guides, release notes, benchmark acceptance     | A to F     |

_Table 6: Accepted dependency order for the call-site work._

Tasks A and B are independent and start first. Task C depends on A, D on C, E
and F on D, and G on the integrated result. Task G must not be marked complete
on the strength of this design alone.

### Dependency of ADR 0020

The foreign-handler compatibility adapter (ADR 0020, [issue #733][issue733])
cannot release until this contract is implemented. This RFC supplies the
caller-location contract, including the rule that user wrappers are counted and
`stacklevel` selects the caller. It also supplies the `CallSiteState` cases
with their explicit unknown values, the owned fields that `record_to_dict`
exposes, and the Rust-origin fallback for bridge records. As the
foreign-handler compatibility assessment notes, worker-side inspection cannot
supply these values.

## Alternatives considered

- **Read frames on the worker.** Rejected by ADR 0015, because it reports the
  dispatcher.
- **Retain `Py<PyFrame>` or resolve lazily.** Rejected, because it retains
  frames and their locals.
- **Private CPython frame layout.** Rejected by ADR 0015. A later C API shortcut
  needs its own evidence.
- **Clamp `stacklevel` to the outermost frame.** Rejected, because it reports a
  misleading location as if it were exact.
- **Skip wrappers by name or file.** Rejected, because names are not stable
  selectors. `stacklevel` is explicit.
- **Derive `module` from `__name__`.** Rejected, because the stdlib field is
  filename-derived and reading the globals mapping conflicts with CS-6.
- **Charge call-site bytes to `CaptureBudget`.** Rejected, because it would
  silently shrink the exception and stack allowance.

## Accepted decisions

These decisions were outstanding when the RFC was proposed. Acceptance on
2026-12-17 adopted each recommendation as written.

1. **`stacklevel` range and walks beyond the stack.** Adopted. Values outside 1
   to 64 raise `ValueError`, validated before the gate even when the logger is
   disabled. A walk beyond the stack yields `Unavailable`; do not clamp, and do
   not warn when capture is off.
2. **Frame-access failures and process-control exceptions.** Adopted. A
   `BaseException` that is not an `Exception`, raised during frame access,
   propagates before admission, so no record is enqueued. Ordinary exceptions
   become `Unavailable` with a lost-frame record. An interrupt must not be
   swallowed or turned into a logged record.
3. **Truncation, lossy decoding and the scan window.** Adopted. The ceilings
   (summing to 2048 bytes, equal to CS-6), the 4 KiB scan window and the U+FFFD
   replacement are accepted. Surrogate replacement is a documented divergence.
   A different window is an RFC change and must keep the work bound CS-6
   states. Windows prefix resolution uses a bounded first-4-KiB probe, so at
   most 8 KiB of `co_filename` is inspected per capture.
4. **`module_path` for Python-origin records.** Adopted. The `__name__` read is
   removed, so `module_path` is empty for Python callers and the stdlib
   `module` comes from the call site. CS-6 rules out reading the globals
   mapping, and a single filename-derived `module` removes the disagreement
   recorded under Discrepancies. Document the value change. Keeping the lookup
   would cost one dictionary read and could be kept only if measurement shows
   it is within the envelope.

## Recommendation

This RFC is accepted, with decisions 1 to 4 settled above. Implementation
starts with tasks A and B, the frame-boundary fixtures and the measurement
harness, which map to roadmap tasks 3.7.1 and 3.7.2. The projections then
depend on the owned ledger, as Table 6 sets out. ADR 0015 records the
acceptance in its 2026-12-17 addendum. The foreign-handler compatibility record
for [issue #733][issue733] should be revised to match the `Unavailable` and
`<unknown>` contracts defined here.

[adr0012]: ../adrs/adr-0012-message-interpolation-and-layout-styles.md
[adr0015]: ../adrs/adr-0015-python-call-site-fields.md
[issue728]: https://github.com/leynos/femtologging/issues/728
[issue730]: https://github.com/leynos/femtologging/issues/730
[issue731]: https://github.com/leynos/femtologging/issues/731
[issue733]: https://github.com/leynos/femtologging/issues/733
[t1]: https://github.com/leynos/femtologging/issues/791
[t2]: https://github.com/leynos/femtologging/issues/792
[t3]: https://github.com/leynos/femtologging/issues/793
[t4]: https://github.com/leynos/femtologging/issues/794
[t5]: https://github.com/leynos/femtologging/issues/795
[t6]: https://github.com/leynos/femtologging/issues/796
[t7]: https://github.com/leynos/femtologging/issues/797
[conv]: ../../rust_extension/src/convenience_functions.rs
[convm]: ../../rust_extension/src/logger/convenience_methods.rs
[logmod]: ../../rust_extension/src/logger/mod.rs
[producer]: ../../rust_extension/src/logger/producer/mod.rs
[filters]: ../../rust_extension/src/filters/mod.rs
[logrec]: ../../rust_extension/src/log_record.rs
[pyfmt]: ../../rust_extension/src/formatter/python.rs
[view]: ../../rust_extension/src/filters/python_callback/record_view.rs
[caller]: ../../rust_extension/src/traceback_capture/frames/caller.rs
[frames]: ../../rust_extension/src/traceback_capture/frames.rs
[limits]: ../../rust_extension/src/traceback_capture/limits.rs
[reserved]: ../../rust_extension/src/log_context/reserved.rs
[adaptrec]: ../../femtologging/_adapter_record.py
[stub]: ../../femtologging/_femtologging_rs.pyi
[config]: ../../femtologging/config.py
[ug]: ../users-guide.md#differences-from-the-standard-library
[bench]: ../benchmarking-and-optimization-design.md#111-regression-gates
[picologging-producer]: https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx

[^1]: [CPython 3.12 logging reference](https://docs.python.org/3.12/library/logging.html#logrecord-attributes),
    including `Logger.findCaller`, `stacklevel` and `LogRecord` attributes.

[^2]: Picologging 0.9.3 [producer frame capture][picologging-producer]. Its
    caller supplies a fixed stack level of 1.
