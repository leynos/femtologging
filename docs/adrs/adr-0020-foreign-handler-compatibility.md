# Architectural decision record (ADR) 0020: foreign handler compatibility

## Status

Accepted — 2026-12-10, for [issue #733][issue]. This change contains no
production implementation. [RFC 0008][rfc0008] is the implementation RFC that
this acceptance authorizes; phase 3 roadmap entries and dependent
implementation issues follow acceptance of that RFC.

## Date

2026-12-01.

## Context and evidence

The assessed repository baseline is commit
`161cf13973ed256d4a87a069906c383bc48f5ac5`. The comparison targets are CPython
3.12 `logging` and picologging 0.9.3, rather than an unspecified latest
release. The [migration guide][migration] and [users' guide][guide] document
the local handler and record-shape boundaries.

Reconciliation after the 2026-12-01 rebase retains this proposed scope. The
newly merged migration guide confirms the stdlib-only bridge and the need to
rewrite picologging subclasses today. Its isolated baseline runner in
`tests/picologging_baseline.py` and support module provide version checks,
explicit interpreter selection and a minimal child environment; the future RFC
should reuse those facilities for real-library evidence instead of introducing
another baseline harness or installing picologging in ordinary tests.

The target also replaces unsafe dispatch publication with `ArcSwap` and forbids
`unsafe_code`, alongside stricter panic-style Clippy rules. This proposal
continues to reuse that dispatch route; future Rust integration must respect
those rules rather than restoring pointer-based publication. These upstream
changes neither implement the proposed adapter nor accept this ADR.

Rebase validation also exposed a free-threaded test-handshake race. The
file-handler close scenarios now observe the existing in-flight wait diagnostic
before probing closed behaviour, rather than assuming a GIL hand-off. The fork
tests capture and check the expected multithreading warning. Both repairs are
test-only; neither changes handler behaviour or the proposed adapter scope.

Python handlers implement `handle(logger, level, message)` without a required
base class. Optional `handle_record(record)` receives a dictionary.
[ADR 0007][dispatch] establishes shared dispatch shards: invoking a handler is
not a synchronous callback on the logging caller's thread.

[`StdlibHandlerAdapter`][adapter] requires a `logging.Handler` instance. It
constructs a `logging.LogRecord`, applies the wrapped handler's level, and calls
`handle()` once. Base stdlib `handle()` applies filters and acquires the
handler lock before `emit()`; an override owns its own behaviour.[^stdlib]

Picologging's `Handler_handle` likewise filters, locks and invokes `emit()`.
Its logger dispatches inline and checks handler levels. Its native formatter
checks for a picologging `LogRecord`; sharing attribute names does not make a
stdlib record a supported
substitute.[^pico-handler][^pico-logger][^pico-format] This is source evidence,
not an executed cross-interpreter compatibility test.

[`_make_log_record`][record] already translates available filename, line,
timestamp, thread metadata, structured fields and rendered exception/stack
payloads. It uses `pathname="<unknown>"` and `lineno=0` when location metadata
is absent, and does not populate `funcName`. It sets final message text as
`msg`, empty `args`, and `exc_info=None`. Rendered exception text does not
reconstitute live exception objects or tracebacks. Constructor defaults cannot
establish producer provenance for missing metadata.

## Decision drivers

- Reuse existing foreign handler subclasses without requiring an `emit()`
  rewrite or pretending their native record types are interchangeable.
- Preserve bounded shared dispatch and owned data crossing the queue boundary.
- Make differences in location, record shape, threading and lifecycle explicit.
- Reuse existing translation policy without adding a general plugin framework.

## Proposed direction

In the context of migrating CPython and picologging handler subclasses, facing
incompatible record types and execution models, this proposal selects an
explicit optional picologging handler adapter alongside `StdlibHandlerAdapter`,
rejects a universal stdlib bridge and implicit `emit()` detection, achieves
foreign-handler reuse with stated boundaries, and accepts asynchronous delivery
and a deliberately limited compatibility surface.

The proposed adapter accepts picologging `Handler` instances and constructs
picologging records. Picologging remains optional: importing femtologging must
not require it. The implementation RFC must define installation and supported
interpreter combinations against the 0.9.3 baseline before release claims.

Both adapters must enter the wrapped `handle()` path exactly once for records
that pass the wrapped severity threshold. Neither calls `emit()` directly or
adds a second handler lock. Base handlers retain their filter/lock/emission
sequence; custom `handle()` overrides retain responsibility for their internals.

The native femtologging handler protocol remains the default. The stdlib
adapter continues to support stdlib handlers only. The new adapter is an
external protocol boundary, not a promise to preserve obsolete private
femtologging APIs.

## Scope and compatibility boundaries

### Record shape and caller capture

The existing [call-site assessment, issue #728][callsite], owns the upstream
record-shape decision. Release of the new adapter requires that accepted
caller-location contract and its implementation for supported Python logging
entry points; completion of the assessment alone is insufficient. It must
define wrapper skipping, source filename, line and function capture, and
explicit unknown values for producers without source information. It must
preserve producer timestamp and thread provenance where available. Worker stack
inspection cannot recover the logging call site.

The RFC must map every promised picologging record field, including message,
levels, location, time, thread identity, structured context, exception text and
stack text. It must distinguish captured values, derived values and unknowns. A
field absent from the capture contract cannot silently inherit a worker's
identity. Live traceback reconstruction, original message arguments and
complete stdlib/picologging `LogRecord` equivalence are outside this scope.

### Threads, locks and lifecycle

Invocation stays on shared dispatch workers. Captured `contextvars` can travel
with the existing Python dispatch route; `threading.local`, UI-thread affinity
and synchronous exception delivery do not. Handlers requiring those properties
are unsupported. The adapter does not offer a synchronous mode.

Handlers must not wait for a flush of the dispatch work currently invoking
them. Shared picologging handlers are unsupported in the initial scope: one
wrapped instance must belong exclusively to one adapter on one logger, with no
concurrent direct use or use through another wrapper. Picologging 0.9.3 waits
for its native handler mutex without releasing the global interpreter lock
(GIL). If `emit()` releases the GIL, a second entrant can hold the GIL while
waiting for that mutex, preventing the first entrant from finishing. The native
mutex alone therefore cannot make cross-shard sharing safe.

The RFC must specify rejection of duplicate attachment and wrapping, the
exclusive-ownership contract for external callers, and quiescence before
lifecycle operations can overlap emission. Any later shared-handler proposal
requires serialization that releases the GIL while waiting and covers every
entry route. This restriction does not change existing stdlib adapter support.
Handler code can block a shard, and arbitrary Python callbacks cannot be given
a hard cancellation guarantee by this adapter.

The RFC must specify failure reporting, flush ordering and ownership of
`close()`, including prevention of concurrent external use. Existing forwarding
methods are a reuse candidate, not proof of safe shared ownership. It must also
address lock-order risks when handler code calls configuration APIs.

### Native formatter limitation

The initial scope excludes picologging 0.9.3 native formatters that use
`asctime` without an explicit `datefmt`. In `Formatter_format`, that branch
passes an uninitialized character buffer to `%s` formatting.[^pico-format] The
RFC must specify rejection before entering native formatting, including how
formatter changes during adapter ownership are prevented or revalidated. It
must require a real-handler boundary test that demonstrates rejection without
executing the unsafe branch, plus a supported explicit-date-format case. This
assessment does not patch the upstream dependency or claim that arbitrary
custom formatter code can be inspected for safety.

### Reuse boundary

Reuse the `FemtoRecord` schema, severity mapping and bounded payload rendering
in `_adapter_record`, `_exception_rendering` and `_payload_formatting`. Factor
common field derivation only where both record constructors need it; retain
separate native constructors and framework-specific field assignment. Do not
convert a stdlib record by copying its entire attribute dictionary into a
picologging object. Keep dispatch in the existing Python handler route and
shared shards; introduce no second queue or worker pool for this adapter.

## Alternatives considered

| Alternative                                                | Disposition and reason                                                                                                                                                       |
| ---------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Advertise `StdlibHandlerAdapter` for every foreign handler | Rejected: its type check and output record target stdlib; native picologging formatting is not structural duck typing.                                                       |
| Detect any object with `emit(record)`                      | Rejected: the method name identifies neither record type nor filtering, locking and lifecycle policy.                                                                        |
| Invoke foreign handlers synchronously                      | Rejected: changes shared dispatch, caller latency and failure semantics rather than adapting the existing boundary.                                                          |
| Add no picologging bridge                                  | Rejected as the proposed long-term scope: forces handler rewrites despite the existing explicit adapter precedent; remains the current behaviour until implementation ships. |
| Ship immediately with undocumented missing fields          | Rejected: formatter success on a small example would conceal the caller-location and provenance gaps.                                                                        |

## Acceptance and downstream work

Maintainer acceptance resolves whether the explicit adapter scope above is
wanted. It does not certify runtime compatibility. Once accepted, the RFC must
cover the field matrix, optional dependency boundary, shared translation,
threading/locking, failure and lifecycle contracts, and migration limitations.
These are also the proposed RFC outline for review.

The RFC must require real picologging 0.9.3 handlers and formatters in boundary
tests, alongside stdlib regression coverage. Evidence must demonstrate mapped
levels, one filter/emit path, rejected records, call-site provenance,
structured fields, exceptions, caller versus worker context, concurrent
sharing, failure containment and orderly flush/close. An emit-only double
cannot validate native record acceptance. Unsupported interpreter combinations
must be reported rather than counted as passing compatibility evidence.

After RFC acceptance, add a phase 3 workstream with separately reviewable
outcomes: caller-location capture, shared field translation and the optional
adapter, then boundary validation and migration guidance. Adapter release
requires caller capture and native-record integration evidence; migration
claims require the validation results. Reconcile existing record-shape work
before filing dependencies so this assessment does not create duplicate tasks.
No roadmap number or downstream issue is allocated before RFC acceptance.

## Consequences

- The selected target supports picologging handlers through an explicit adapter
  while keeping stdlib support and native handlers distinct.
- Call-site capture, native-record verification and worker/lifecycle contracts
  become prerequisites, with ongoing optional-dependency test costs.
- Issue #733 remains incomplete until the ADR and RFC are accepted and merged,
  and phase 3 tasks are filed with dependencies; production work is separate.

[issue]: https://github.com/leynos/femtologging/issues/733
[rfc0008]: ../rfcs/rfc-0008-picologging-handler-adapter.md
[callsite]: https://github.com/leynos/femtologging/issues/728
[guide]: ../users-guide.md#write-a-custom-handler-in-python
[migration]: ../picologging-migration-guide.md#4-rewrite-custom-handlers
[dispatch]: adr-0007-bounded-logger-cardinality-and-shared-dispatch.md
[adapter]: ../../femtologging/adapter.py
[record]: ../../femtologging/_adapter_record.py

[^stdlib]: [CPython 3.12 logging reference](https://docs.python.org/3.12/library/logging.html#handler-objects).

[^pico-handler]: [picologging 0.9.3 handler source](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/handler.cxx).

[^pico-logger]: [picologging 0.9.3 logger source](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx).

[^pico-format]: [picologging 0.9.3 formatter source](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/formatter.cxx).
