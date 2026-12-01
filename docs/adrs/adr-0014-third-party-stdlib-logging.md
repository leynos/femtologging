# Architectural decision record (ADR) 0014: third-party stdlib logging

## Status

Proposed. This record recommends an integration policy; it does not claim an
implemented ingress adapter or change the default behaviour of stdlib logging.

## Date

2026-12-01.

## Context and problem statement

Applications may use femtologging while their dependencies call Python's
`logging.getLogger()`. Configuring a femtologging formatter does not configure
those separate stdlib loggers. A common output format therefore needs an
explicit route between the systems, with clear ownership of filtering, context
capture, source metadata, and shutdown.

At baseline commit `161cf13973ed256d4a87a069906c383bc48f5ac5`, inspected on
2026-12-01, `StdlibHandlerAdapter` sends femtologging records to a wrapped
stdlib handler. It is an outbound adapter, not stdlib ingestion.[^1] The native
registry and dispatch design already bounds logger cardinality; creating a
native logger for every incoming dependency name would undermine that
design.[^2]

The [structured-field proposal][fields] supplies a typed domain record. Its
[JSON][json] and [key/value][keyvalue] renderers can format imported records
without owning the stdlib registry. Python's documented logger and handler
pipeline supplies the external compatibility basis.[^3] These RFCs remain
proposals. The maintainer request of 2026-12-01 supplies scope; no feature
terms-of-reference or implementation evidence exists for this decision.

## Decision drivers

- Applications must choose whether and where dependency records enter femto.
- Libraries must retain their source identity and ordinary stdlib behaviour.
- Both systems' configured gates must remain effective and understandable.
- Worker queues must carry captured data without retaining source records.
- Integration must preserve bounded registry use and prevent bridge cycles.

## Requirements

| ID        | Required behaviour                                                                                                           |
| --------- | ---------------------------------------------------------------------------------------------------------------------------- |
| STDLIB-01 | Preserve independent registries and default behaviour; require explicit application installation of ingress.                 |
| STDLIB-02 | Route through a fixed configured femtologging target while retaining each record's source identity.                          |
| STDLIB-03 | Respect stdlib source gates and femtologging destination gates without resetting either configuration.                       |
| STDLIB-04 | Preserve supported source severity, creation time, message, callsite, and available exception data through producer capture. |
| STDLIB-05 | Import supported scalar extras without mutating the source record or invoking arbitrary extra-value serializers.             |
| STDLIB-06 | Prevent cycles across native queues and the outbound adapter using preserved private provenance.                             |
| STDLIB-07 | Bound retained capture and diagnostics; contain ordinary malformed-record failures.                                          |
| STDLIB-08 | Leave attachment, duplicate suppression, and shared-runtime lifecycle ownership with the application.                        |

_Table 1: Integration requirements for the proposed ingress boundary._

## Options considered

| Option                                                     | Application control | Shared rendering                            | Consequence                                                                  |
| ---------------------------------------------------------- | ------------------- | ------------------------------------------- | ---------------------------------------------------------------------------- |
| Keep separate systems with no ingress                      | Complete            | Requires separate configuration             | Does not meet the requested common-output use case.                          |
| Add an explicitly installed stdlib handler                 | Complete            | Uses existing femto handlers and formatters | Requires a defined translation and cycle contract.                           |
| Automatically capture the stdlib root logger               | Implicit            | Yes                                         | Changes unrelated library and host configuration at import or setup time.    |
| Replace stdlib logger classes or record factories globally | Global intervention | Potentially                                 | Couples every producer to femtologging and risks existing application hooks. |

_Table 2: Alternatives for collecting third-party stdlib records._

Select the explicit handler. Retain separate operation as the default. Reject
automatic interception and global logger or factory replacement; those options
give a logging library control that belongs to its host application.

## Proposed direction

### Ownership and dispatch

Add an opt-in `logging.Handler` ingress adapter in a follow-on implementation
workstream. The application attaches it to selected stdlib loggers or the
stdlib root and supplies a fixed femtologging dispatch target. Installing the
adapter does not change source levels, propagation, existing handlers, native
levels, or either registry. A reusable library must not install it globally.

Normal stdlib admission happens before the handler receives a record. Ingress
then applies the configured native target's level and filter policy and sends
accepted records through that target's normal handler and propagation path. It
must not bypass native gates or enable a record already rejected upstream.
Closing the adapter detaches or releases only resources that it owns; it must
not call global `logging.shutdown()` or close shared native handlers.

Routing identity and record identity are separate. A constant target such as
`dependencies` controls native dispatch; `record.name` remains the source
logger name used in output and record-name filters. A source called
`urllib3.connectionpool` must not acquire the name `dependencies` in JSON.
Ingress must not call `get_logger(record.name)` for each record. This keeps
native registry growth independent of the number of source names.

Applications choose one attachment point for each intended delivery path.
Attaching ingress to both a child and an ancestor while propagation remains
enabled can submit the same source record twice. The adapter does not silently
rewrite that hierarchy or deduplicate legitimate repeated emissions.

### Severity policy

Ingress uses an exact built-in integer `levelno` as the severity authority. It
ignores the supplied `levelname` when choosing the native level, so a renamed
or inconsistent textual level cannot alter filtering.

| Stdlib numeric level | Native level |
| -------------------- | ------------ |
| `5`                  | `TRACE`      |
| `10`                 | `DEBUG`      |
| `20`                 | `INFO`       |
| `30`                 | `WARN`       |
| `40`                 | `ERROR`      |
| `50`                 | `CRITICAL`   |

_Table 3: Exhaustive supported ingress severity mapping._

All other values, including `0`, custom numeric levels, `bool`, and integer
subclasses, cause a counted record drop with a bounded diagnostic. Do not
round, clamp, infer severity from a name, or add an arbitrary native level.
This deliberately limits compatibility with frameworks that define custom
levels. Such applications retain their stdlib handlers or normalize levels
explicitly before ingress. Accepting custom severities requires a separate
change to the native level contract.

### Source capture and field admission

Ingress creates a private record view before formatting, filtering, or
enrichment. It must not modify the source `LogRecord`, its `args`, or its
`exc_text` cache: other stdlib handlers may still consume that record.

After level admission, evaluate standard `LogRecord.getMessage()` semantics
once on the producer: render `msg` and apply stdlib `%` interpolation to
`args`. Do not reinterpret the result using femto message-style settings.
Preserve the source logger name, finite creation timestamp, pathname and line
number, and available function information. Do not recapture the adapter's own
clock or callsite. Import available exception and stack data into owned native
payloads before dispatch; source traceback objects must not enter a worker
queue.

An internal native record-import operation is therefore required. Calling a
public native logging method with the rendered message would recapture the
bridge's metadata and cannot satisfy STDLIB-04. Existing Python-handler context
transport remains governed by [ADR 0003][filters]; it is not a licence to
retain the incoming record or its message arguments.

Copy source custom attributes into the per-event field layer using RFC 0002's
exact scalar types, reserved-name policy, and field budgets. Import keys in
lexical order. Omit unsupported, reserved, or over-budget custom fields, count
the omission, and continue with the original event and other admissible fields.
Never stringify arbitrary extra values. Core source metadata and the private
provenance tag are not user fields and cannot be overwritten by them.

Admit source extras first, then read ambient femtologging context at ingress
and fill missing keys in lexical order while budget permits. Omit and count
defaults that cannot fit; ambient fields must not displace source extras. This
contained ingress admission differs from RFC 0002's all-or-error explicit
femtologging field maps. It must not raise a field-admission error through a
third-party logging call. The route adds no implicit bound fields. A configured
[ContextVarFilter][context-filter] supplies absent fields within the remaining
budget. JSON and key/value formatters read the resulting owned snapshot.

The capture boundary is the execution context in which ingress receives the
record. If an application places a stdlib queue before ingress, its original
producer context may already be absent. `QueueHandler.prepare()` can also
remove arguments and exception information.[^4] Ingress cannot reconstruct
discarded data. Applications requiring producer context must place ingress on
that producer path or explicitly capture context upstream.

### Failure, provenance, and lifecycle

Malformed required metadata and ordinary interpolation failures drop the
affected record, increment a reason-specific counter, and issue a bounded,
rate-limited diagnostic outside the normal logging route. Invalid extras drop
only those fields. Diagnostics must not format rejected values, include
unbounded source names, or call either logging system recursively.
`KeyboardInterrupt`, `SystemExit`, and `MemoryError` retain their
process-control or resource-failure behaviour; this policy does not promise to
contain them.

Every bridge traversal carries private routing provenance in the owned native
record and its outbound stdlib view. Ingress rejects a record that has already
traversed femtologging. The outbound adapter must mark native-origin records
too. The marker survives the supported native queue and outbound translation;
it is excluded from user extras and rendered output. A thread-local recursion
guard alone is insufficient because a cycle can return on a worker thread.

This guard covers the supported adapters when provenance survives. It cannot
guarantee cycle prevention through a third-party transport that strips the
marker or creates a fresh unrelated record. The application must break that
route explicitly. Re-entrancy diagnostics must not themselves re-enter ingress.

Ingress follows the target's existing queue-capacity and shutdown policy. The
host owns installation, removal, and draining; destruction of one ingress
handler must not stop a shared target or other adapters using it.

## Consequences and compatibility

Dependency records can share native formatters without changing dependency
code. Separate registries, opt-in installation, and fixed targets preserve
application control. Record-name filters observe source names even though
routing uses a different configured name.

The bridge introduces producer conversion cost and a deliberately narrower
input contract than arbitrary stdlib record mutation. Custom levels and
non-scalar extras need explicit application adaptation. Failures remain
observable through bounded counters rather than hidden coercion. No source
compatibility shim or alternate legacy ingress is introduced.

Stdlib message conversion can execute application Python code before returning.
Retained-data bounds cannot limit that code's execution time or transient
allocation. Exact scalar admission avoids those conversions for extra values;
it does not impose a sandbox on message interpolation.

## Verification obligations

These are planned release gates, not completed results.

| Obligation | Required evidence                                                                                                                            | Witness and negative control                                                                                                                        |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| STDLIB-V1  | STDLIB-01, STDLIB-03, STDLIB-08: installation and removal preserve both configurations; source and destination gates act independently.      | Emit a non-empty admitted record, then reject it at each gate separately; no installed ingress means no native delivery.                            |
| STDLIB-V2  | STDLIB-02, STDLIB-04: many distinct source names retain their metadata through one native target.                                            | Compare original source names, times and callsites with delivered records; native registry size stays constant.                                     |
| STDLIB-V3  | STDLIB-04: exhaust the numeric level table and unsupported cases.                                                                            | A forged level name cannot change the mapped severity; custom levels and `True` increase the rejection counter.                                     |
| STDLIB-V4  | STDLIB-04, STDLIB-05, STDLIB-07: producer capture preserves interpolation, source exceptions, scalar extras, and source-record immutability. | Delay dispatch, change source objects and context, and verify captured output; a later stdlib handler observes the unchanged original record.       |
| STDLIB-V5  | STDLIB-05, STDLIB-07: invalid fields, combined source/ambient budgets, and message failures exercise distinct failure paths.                 | Valid source fields survive an invalid sibling and excess ambient defaults; no custom extra `str()` runs; a failed message causes one counted drop. |
| STDLIB-V6  | STDLIB-06, STDLIB-08: cycles terminate across an actual queue and outbound adapter, and one adapter can close without stopping another.      | First prove one event traverses each direction, then connect the cycle and observe bounded delivery and a loop rejection.                           |

_Table 4: Acceptance evidence for stdlib ingress policy._

## Outstanding decisions and handoff

The architectural recommendation is explicit ingress with the contracts above;
maintainer acceptance remains outstanding. Implementation requires a follow-on
ingress RFC defining its public constructor, internal record-import schema,
retained message and metadata bounds, and cached exception-text representation.
These are required design deliverables before implementation, not permissions
to omit source preservation or bounds.

That RFC and its execution plan must carry STDLIB-01 through STDLIB-08 and
STDLIB-V1 through STDLIB-V6. Recheck this decision when native levels,
metadata, callback ordering, adapter translation, or shutdown semantics change.
No performance or interoperability result is asserted by this proposal.

[fields]: ../rfcs/rfc-0002-typed-structured-fields.md
[context-filter]: ../rfcs/rfc-0004-contextvar-filter.md
[json]: ../rfcs/rfc-0005-json-formatter.md
[keyvalue]: ../rfcs/rfc-0006-key-value-formatter.md
[filters]: adr-0003-python-stdlib-filter-parity.md

[^1]: [Outbound stdlib adapter at the inspected baseline][adapter-source].
[^2]: [ADR 0007: bounded logger cardinality and shared dispatch][cardinality].
[^3]: [Python logging reference][logging-reference].
[^4]: [Python QueueHandler documentation][queue-reference].

[adapter-source]: https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/femtologging/adapter.py
[cardinality]: adr-0007-bounded-logger-cardinality-and-shared-dispatch.md
[logging-reference]: https://docs.python.org/3/library/logging.html
[queue-reference]: https://docs.python.org/3/library/logging.handlers.html#logging.handlers.QueueHandler.prepare
