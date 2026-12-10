# Architectural decision record (ADR) 0022: decline LogRecord factories

## Status

Proposed for acceptance through [issue #736][issue]. The recommendation is to
**decline implementation** of a record-factory equivalent. This assessment
changes no production behaviour and requires no RFC or phase 3 roadmap tasks.

## Date

2026-12-01.

## Context and baselines

CPython 3.12 `logging` exposes `getLogRecordFactory()` and
`setLogRecordFactory()`. The latter changes the module-wide callable used to
construct records, enabling a custom record class or creation-time attributes.
Factories can chain by calling the previous factory. In `Logger.makeRecord`,
construction precedes application of `extra`.[^cpython]

Picologging 0.9.3 has no record factory and always uses `LogRecord`, as its
limitations page states.[^picologging] A factory is therefore a CPython
compatibility gap, not a picologging-parity gap. The migration guide already
records that distinction in [section 10][migration].

Femtologging owns its event in Rust as `FemtoLogRecord`, with owned message
text and `RecordMetadata`. Native handlers consume that structure; custom
Python handlers receive strings or a dictionary through `handle_record()`.
There is no application-selected Python record object preserved through the
pipeline. A Python factory would require a new conversion contract at the
foreign function interface (FFI), rather than substitution of a constructor.

### Existing Python views are not a factory contract

`create_filter_record` in
[`record_view.rs`](../../rust_extension/src/filters/python_callback/record_view.rs)
uses `logging.makeLogRecord()` to build a temporary callback-filter view.
CPython's implementation invokes its configured factory before updating the
result with the supplied dictionary.[^source] Consequently, a configured stdlib
factory can already run when this view is created. This is not a
femtologging-wide creation hook: it is conditional on callback filtering,
receives construction placeholders before the event dictionary is applied, and
does not substitute the Rust event or preserve the Python class downstream.

Conversely, `_make_log_record` in
[`_adapter_record.py`](../../femtologging/_adapter_record.py) constructs
`logging.LogRecord` directly for `StdlibHandlerAdapter`, bypassing the stdlib
factory. Neither path establishes consistent factory invocation across native
handlers, callback filters and adapter handlers. This assessment leaves both
paths unchanged and does not promise incidental factory behaviour as an API.

## Assessment of need

The primary use case is attaching application fields, already supported by
[structured fields and scoped context][fields] and [callback filters][filters].

| Requirement                                               | Existing mechanism    | Remaining difference from a CPython factory                                          |
| --------------------------------------------------------- | --------------------- | ------------------------------------------------------------------------------------ |
| Add data known at a log call                              | `extra=`              | Supported scalar values become string metadata; arbitrary objects are not retained.  |
| Add request or task context to several calls              | `log_context()`       | Python context is task-local; native Rust context is separate and thread-local.      |
| Compute fields centrally for configured loggers           | Callback filters      | Requires filter configuration; no unconditional module-wide construction hook.       |
| Supply custom record methods, identity or lazy properties | No equivalent         | Dictionaries and owned Rust records do not preserve a Python subclass.               |
| Support an integration that installs a stdlib factory     | No general equivalent | The integration must move enrichment to supported seams or remain on stdlib logging. |

`extra` and context reject reserved field names and unsupported values.
Callback filters can contribute supported non-reserved enrichment; they cannot
replace the owned record with an arbitrary object. These restrictions are
deliberate ownership and compatibility boundaries, not complete factory
equivalence.

A factory would add global installation convenience and custom-object
semantics. The former overlaps with configured enrichment, while the latter is
not a demonstrated requirement of issue #736. No concrete consumer requiring
custom record identity or methods is identified by this assessment. Therefore,
the CPython compatibility benefit does not currently justify a new core API;
the picologging baseline supplies no additional need.

## Options considered

1. **Keep the existing enrichment seams.** Retain `extra=`, `log_context()` and
   callback filters. This satisfies application-field use cases without a new
   global hook. Selected, accepting migration work for factory-based clients.
2. **Add a producer-side Python factory and snapshot its result.** A factory
   could compute fields after level admission, before filtering and dispatch.
   Snapshotting would still discard custom methods, identity and laziness, so
   it would be another enrichment API rather than full CPython compatibility.
   It would need rules for precedence, reserved fields, invalid results,
   exceptions, recursion, replacement during concurrent logging and native Rust
   emission. Declined without a distinct consumer need.
3. **Carry factory-created Python objects through queues.** This could preserve
   object identity but changes ownership, mutation visibility, finalization and
   shutdown semantics. Workers would need Python attachment when using those
   objects. Declined: it conflicts with the owned native-record boundary.

For the producer-side option, each admitted record using the hook would execute
Python on the producer thread, with interpreter attachment and global
interpreter lock (GIL) requirements where applicable. The factory could block,
raise, recurse or allocate before queue admission, even if a later filter or
full queue discards the record. Existing callback filters already opt into
Python work; a new global hook would broaden that cost. No quantitative
performance regression is claimed without measurements. Moving the hook to a
worker would instead change context capture timing and object lifetimes.

## Decision

In the context of CPython compatibility and picologging migration, facing
application enrichment needs across an owned Rust record boundary, this
proposal selects the existing structured-field and callback-filter seams,
rejects a new global factory or queued custom Python record, achieves a stable
ownership model without duplicate enrichment APIs, and accepts that clients
requiring custom record types must redesign or retain stdlib logging.

Reconsider only when a concrete integration demonstrates behaviour that cannot
be expressed through the existing seams. A subsequent proposal must specify
invocation coverage and ordering, native-emission behaviour, conversion and
failure semantics, concurrent replacement, lifetime handling and measured
producer cost. If implementation is then chosen, an RFC and phase 3 roadmap
steps and tasks must precede production changes.

## References

[^cpython]: [CPython 3.12 logging reference: setLogRecordFactory](https://docs.python.org/3.12/library/logging.html#logging.setLogRecordFactory).
[^picologging]: [Picologging limitations: no Log Record Factory](https://microsoft.github.io/picologging/limitations.html).
[^source]: [CPython 3.12.0 logging source: makeLogRecord and Logger.makeRecord](https://github.com/python/cpython/blob/v3.12.0/Lib/logging/__init__.py).

[issue]: https://github.com/leynos/femtologging/issues/736
[migration]: ../picologging-migration-guide.md#10-rebuild-record-dependent-code
[fields]: ../users-guide.md#attach-fields-to-a-block-of-code
[filters]: ../users-guide.md#filter-and-enrich-records

## Consequences

- Factory-dependent CPython integrations need explicit migration; picologging
  0.9.3 users lose no supported factory capability.
- The deliverable is this assessment and recommendation. No production API,
  RFC or implementation roadmap task is introduced.
- Acceptance remains subject to review and merge; future evidence can
  supersede this decision without treating incidental Python views as parity.
