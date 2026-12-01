# RFC 0004: ContextVarFilter

## Preamble

- **RFC number:** 0004
- **Status:** Proposed
- **Created:** 2026-12-01
- **Audience:** application authors and logging-runtime implementers.
- **Scope:** import selected application-owned context variables into records.

## Summary

Add `ContextVarFilter`, a filter that reads explicitly selected
`contextvars.ContextVar` objects on the calling thread and supplies fields
missing from the record. Applications retain ownership of their request and
trace context. The helper uses the existing callback-filter attachment model;
it adds no global context registry or processor configuration.

The proposal depends on [typed structured fields][fields] and preserves the
precedence in [bound loggers][binding]: per-call `extra` overrides bound
fields, which override `log_context()` fields. The filter supplies defaults
beneath all three sources.

## 1. Conformance basis and current state

The implementation baseline is femtologging commit
`161cf13973ed256d4a87a069906c383bc48f5ac5`, inspected on 2026-12-01.
[ADR 0003][filter-adr] accepts producer-side Python filter evaluation and
handler-filter snapshots. `PythonCallbackFilterBuilder` already accepts an
object with `filter(record)`; accepted attribute enrichment enters owned native
record data before queueing.[^1]

`log_context()` manages femtologging's own task context. It does not discover
variables that a framework creates independently. Python's `ContextVar.get()`
returns a bound value, otherwise the variable's configured default, otherwise
raises `LookupError`.[^2] This proposal treats that documented interface as an
external assumption; it does not implement context propagation itself.

There is no repository terms-of-reference or domain-context document for this
feature. The 2026-12-01 maintainer request supplies its scope. Companion RFCs
remain proposals, and this document supplies no implementation or approval
evidence. Recheck these baseline claims after changes to callback admission,
typed fields, or handler-filter ordering.

## 2. Requirements

| ID    | Required behaviour                                                                                                | Design owner      |
| ----- | ----------------------------------------------------------------------------------------------------------------- | ----------------- |
| CV-01 | Select variables through an explicit immutable mapping of output keys to `ContextVar` objects.                    | Constructor       |
| CV-02 | Read the current caller's values only when the configured filter runs.                                            | Filter evaluation |
| CV-03 | Supply absent fields only; an existing null value counts as present.                                              | Merge rule        |
| CV-04 | Admit typed values within the shared field limits; omit invalid enrichment without rejecting the original record. | Field admission   |
| CV-05 | Use existing logger and handler filter registration and ordering.                                                 | Configuration     |
| CV-06 | Capture accepted values before asynchronous dispatch, without retaining their Python objects in native records.   | Record boundary   |

_Table 1: ContextVarFilter requirements and their owning mechanisms._

CV-01 excludes automatic enumeration of the execution context and resolution
from variable names. Two variables may have the same introspection name;
selection uses object identity. The helper does not set or reset variables,
install middleware, transfer context across processes, or merge Python and Rust
ambient contexts.

## 3. Proposed design

### 3.1. Construction and public interface

The proposed interface is a filter object compatible with
`PythonCallbackFilterBuilder`. These declarations describe future behaviour.

```python
import contextvars
import logging
from collections.abc import Mapping
from typing import Any


class ContextVarFilter:
    def __init__(
        self,
        variables: Mapping[str, contextvars.ContextVar[Any]],
        /,
    ) -> None: ...

    def filter(self, record: logging.LogRecord) -> bool: ...
```

Construction copies the mapping, validates each target as a `ContextVar`, and
validates output keys with the shared reserved-name and key-size rules. It
rejects a non-mapping, non-string key, or non-`ContextVar` target with
`TypeError`; it rejects an invalid key or more than 64 mappings with
`ValueError`. An empty mapping is valid. Later mutation of the original mapping
has no effect.

The variable type parameter permits heterogeneous application variables;
runtime admission still enforces the exact scalar contract from RFC 0002.

The immutable definition stores keys in lexical order and retains references to
the selected variable objects. It captures no current values at construction.
Concurrent tasks may therefore share one definition. Removal of all configured
references releases the definition and its variable references through the
normal callback-filter lifecycle.

### 3.2. Precedence and capture

For each configured key in lexical order, the helper performs these operations:

1. Inspect the record attribute dictionary. If the key exists, leave it
   unchanged and do not read the selected variable for that key.
2. Call the selected variable's `get()` with no argument. Omit the field on
   `LookupError`; otherwise retain the returned value, including `None`.
3. Apply the shared typed-field admission operation to the candidate and the
   fields already present. If admission succeeds, add the field to the
   temporary record view. Otherwise follow section 3.3.
4. Return `True` after visiting the mapping.

The record already contains the ambient, bound, and per-call fields before a
configured callback runs. CV-03 therefore adds defaults without introducing a
fourth competing precedence mode. Multiple `ContextVarFilter` instances obey
the configured filter order: the first one to supply a previously absent key
wins. Arbitrary application filters can subsequently change fields under their
own existing contract.

For example, a selected variable containing `"framework"` supplies `request_id`
only when no earlier source supplied that key. An ambient `request_id="scope"`,
bound `request_id="operation"`, per-call `request_id="event"`, or existing
`request_id=None` each prevents the selected variable from replacing it.

Accepted scalars become owned native values before the record enters a queue.
Exiting a context, resetting a token, or changing the selected variable after
the logging call cannot change an already captured field. Renderers consume
that snapshot; they do not invoke this filter again.

### 3.3. Admission and failure behaviour

[RFC 0002][fields] owns scalar types, numeric ranges, reserved names, and byte
accounting. The helper uses the same admission operation as other enrichment
paths rather than reproducing its limits in Python. It checks each candidate
against the full current field set, including earlier accepted enrichment.

An unsupported value, non-finite float, oversized value, or exhausted aggregate
budget omits that candidate. Evaluation continues so a later, smaller field can
still fit. Lexical key ordering makes this selection deterministic. The helper
leaves the original fields intact and returns `True`; an invalid field does not
turn a contextual default into a record-dropping filter.

The shared enrichment diagnostic path reports omissions with bounded,
rate-limited messages. Diagnostics name the reason and an escaped, bounded key;
they never stringify the rejected value. The helper invokes no user-defined
`str()`, `repr()`, serializer, or fallback callback.

This omission policy covers expected field-admission failures. It does not
change the existing callback-failure policy for unexpected filter exceptions or
promise recovery from resource exhaustion. The configured callback wrapper
continues to report callback failure and reject the affected dispatch path as
defined by ADR 0003.[^1]

### 3.4. Registration and ordering

Applications select the variable objects in code and register the helper using
the existing builder. The following future example registers a request ID
supplier; a handler selects it through `with_filters(["request_context"])`.

```python
import contextvars

from femtologging import (
    ConfigBuilder,
    ContextVarFilter,
    PythonCallbackFilterBuilder,
)

request_id = contextvars.ContextVar("request_id")
context_filter = ContextVarFilter({"request_id": request_id})
configuration = ConfigBuilder().with_filter(
    "request_context",
    PythonCallbackFilterBuilder(context_filter),
)
```

A logger attachment affects records emitted through that logger. A shared
handler attachment also covers records propagated to that handler. Both run on
the producer thread. Handler chains currently accumulate enrichment across
successive attachments, and each accepted handler keeps its own snapshot; this
proposal preserves that contract.[^3]

The helper remains a normal Python callback for exception-capture ordering. It
does not introduce a special capability declaration that moves it ahead of
earlier filters or changes the existing deferred-capture split.

The first implementation adds no declarative lookup of variable names and no new
`dictConfig()` or `fileConfig()` syntax. A trusted application may use the
existing filter factory mechanism to construct the helper, subject to the
existing `allow_factories` policy. A serialized variable name is insufficient
to reconstruct a `ContextVar` identity.

## 4. Compatibility and migration

The helper is an additive public API. Existing `log_context()` callers and
callback filters retain their ordering and selection behaviour. Adopting the
helper is optional; an application can replace a handwritten equivalent when
its fill-missing policy matches CV-03.

The typed-field change and its consumer migration belong to RFC 0002. This
proposal adds no old and new implementations, deprecated aliases, or source
compatibility shims. No persisted configuration format or wire format changes
solely because the helper exists.

Context propagation remains the application's responsibility at execution
boundaries. The helper sees the context in which the configured filter runs; it
cannot recover a request context lost before that point. The proposed
[stdlib ingress policy][stdlib-adr] imposes the same capture boundary.

## 5. Verification obligations

All obligations below are planned. No implementation results are claimed.

| Obligation | Requirement and acceptance evidence                                                                                 | Witness and negative control                                                                                          |
| ---------- | ------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| CV-V1      | CV-01, CV-02: one shared filter reads two concurrent tasks' distinct values and ignores later source-mapping edits. | Emit non-empty records from both tasks; an implementation that caches the construction-time value fails.              |
| CV-V2      | CV-03: exercise absent, null, ambient, bound, per-call, and earlier-filter values in a table.                       | A variable value different from every existing value detects accidental overwrite; null must remain null.             |
| CV-V3      | CV-04: exercise exact field/byte limits, one-unit overflow, invalid scalars, and a later admissible field.          | The original event and a valid field survive; accepting the oversized candidate or rejecting the entire event fails.  |
| CV-V4      | CV-06: delay the worker until after scope exit and token reset, then compare the delivered typed fields.            | Mutate the variable between emission and worker release; worker-time lookup produces the wrong value.                 |
| CV-V5      | CV-05: combine direct/propagated emission, logger/handler attachment, and native/Python handlers.                   | Observe both handler snapshots and callback thread identity; removing the producer attachment must remove enrichment. |

_Table 2: Required evidence and controls for the context-filter contract._

The integration matrix must cover `asyncio` tasks and explicit thread context
handoff, including ordinary and free-threaded supported Python builds. Tests
exercise Python's real `ContextVar` implementation; mocks must not supply the
isolation property under test. Bounded property generation varies scalar kinds,
mapping order, collisions, and Unicode byte lengths. These checks establish
repository-owned merge and capture behaviour, not a proof of Python's context
implementation.

## 6. Alternatives considered

Automatic scanning would expose unrelated execution state and cannot identify
which variables form a logging contract. Explicit selection gives the
application a stable output-key mapping.

Formatter-time lookup observes a later execution context and makes the output
depend on dispatch timing. Producer capture follows the existing record
ownership boundary.

Overwriting existing keys would let handler placement defeat explicit per-call
fields. A configurable precedence switch would make identical calls mean
different things under different deployments. Fill-missing is the single policy.

Copying values into `log_context()` remains useful when the application owns
request entry and exit. The helper addresses existing framework-owned variables
without duplicating their lifecycle.

## 7. Readiness and handoff

The target adds one helper and reuses the existing callback adapter,
configuration registry, filter order, and diagnostic path. The missing
capability is CV-G1: no public helper currently performs the explicit selection
and fill-missing admission contract. Maintainer acceptance of this RFC and RFC
0002 unblocks its implementation plan. RFC 0003 supplies cross-feature
precedence cases; its implementation is required for those integration cases,
not for basic context-variable selection.

The receiving plan must carry CV-01 through CV-06 and CV-V1 through CV-V5, plus
RFC 0002's admission obligations. The [roadmap](../roadmap.md) records
execution-planning prerequisites; no execution approval is implied. The
helper's producer cost remains unmeasured. A benchmark must separate an empty
mapping, all-present keys, successful enrichment, and rejected enrichment
before publishing performance claims.

No unresolved semantic option remains for the implementer in this proposal.
Maintainer acceptance remains outstanding. Prefer the explicit,
producer-evaluated, fill-missing helper described here.

[fields]: rfc-0002-typed-structured-fields.md
[binding]: rfc-0003-bound-loggers.md
[filter-adr]: ../adrs/adr-0003-python-stdlib-filter-parity.md
[stdlib-adr]: ../adrs/adr-0014-third-party-stdlib-logging.md

[^1]: [Python callback filter implementation at the baseline][callback-source].
[^2]: [Python `contextvars` reference][contextvars-reference].
[^3]: [Handler-filter evaluation at the baseline][handler-source].

[callback-source]: https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/filters/python_callback.rs
[contextvars-reference]: https://docs.python.org/3/library/contextvars.html
[handler-source]: https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/logger/producer/handler_filters.rs
