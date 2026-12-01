# RFC 0003: Bound loggers

## Preamble

- **RFC number:** 0003
- **Status:** Proposed
- **Created:** 2026-12-01
- **Audience:** Application authors, runtime implementers, and reviewers.
- **Scope:** Immutable logger views with reusable structured fields.

## Summary

Add `FemtoLogger.bind(**fields)` and an immutable `BoundLogger` view. The view
carries reusable fields while sharing the original named logger's configuration
and dispatch infrastructure. Resolve fields at emission with fixed precedence:
per-call `extra` overrides bound fields, which override ambient `log_context()`
fields.

Binding neither captures nor changes ambient context. Its creation time does
not affect precedence. The view exposes the same logging call contract as
`FemtoLogger`, including structured exception calls.

## Conformance basis and current state

At commit `161cf13973ed256d4a87a069906c383bc48f5ac5`, Python logging merges
`extra` over task-local context before level admission, but exposes no bound
logger API.[^1] Named loggers share bounded dispatch infrastructure and the
registry has cardinality limits.[^2] Binding must not allocate another named
logger or another queue.

The maintainer's 2026-12-01 design request selects the existing logging model;
this RFC recommends the fixed precedence rule above.
[RFC 0002](rfc-0002-typed-structured-fields.md) owns field types, admission,
and ownership. The
[message interpolation design](../message-interpolation-and-layout-design.md)
owns message arguments and `message_style`; it remains a proposal, with
implementation work tracked separately in
[PR #719](https://github.com/leynos/femtologging/pull/719).

No separate terms-of-reference or domain-context document exists at the
baseline. This RFC records the bounded binding requirements without redefining
the logger's broader configuration or lifecycle contracts.

| Concern and consumer                                          | Baseline gap                                             | Proposed response                   |
| ------------------------------------------------------------- | -------------------------------------------------------- | ----------------------------------- |
| Application: attach operation identity once                   | Repeated `extra` dictionaries                            | `BIND-1`: immutable views           |
| Reviewer: predict overlapping context                         | Two sources, no bound layer                              | `BIND-2`: fixed precedence          |
| Runtime: retain live configuration and bounded infrastructure | Registry allocation is not suitable for per-job identity | `BIND-3`: shared underlying logger  |
| Application: log structured failures consistently             | `exception()` lacks `extra`                              | `BIND-4`: one logging call contract |

_Table 1: Binding requirements and baseline gaps._

## Goals and non-goals

Binding supplies explicit fields for an object, connection, or operation.
Ambient context remains associated with execution; `extra` supplies facts for
one event. Ordinary calls remain valid without a bound view.

Mutable binding, temporal precedence, configurable merge order, automatic
ambient capture at binding, arbitrary field keywords on logging methods,
processor chains, and new logger registries remain outside this proposal.

## Proposed design

### Immutable views

`BIND-1` adds this proposed surface. The annotations refer to existing logger
types and the scalar domain from RFC 0002; the snippets describe future APIs.

```python
class BoundLogger:
    @property
    def logger(self) -> FemtoLogger: ...

    @property
    def context(self) -> Mapping[str, StructuredValue]: ...

    def bind(self, **fields: StructuredValue) -> BoundLogger: ...

    def unbind(self, *keys: str) -> BoundLogger: ...
```

`FemtoLogger.bind(**fields)` returns the first view. Further `bind()` calls
copy or share immutable storage while overlaying supplied fields on the view's
existing bound fields. Even an empty `bind()` returns a view rather than
changing the original. Derived views point directly to the original logger;
they do not build a chain of Python logging wrappers.

Validate and capture bound values when binding. Reject invalid fields with RFC
0002's errors before returning a view. Failed binding leaves the original
unchanged. `context` exposes only bound fields through a read-only mapping; it
never includes ambient fields and never exposes mutable internal storage.

`unbind(*keys)` returns a new view without those bound keys. Non-string keys
raise `TypeError`; a key absent from the original bound map raises `KeyError`.
Validate all keys before producing the result. Repeated keys remove the key
once. Failure leaves the original and all sibling views unchanged.

### Fixed field precedence

`BIND-2` defines the initial merge as right-biased map union:

```python
fields = ambient_fields | bound_fields | per_call_extra
```

Resolve this expression in the caller's execution context for every emission.
The union defines values, not an obligation to allocate three dictionaries.
Validate the final merged map under RFC 0002 after precedence has resolved.
Existing filters remain a subsequent, explicit enrichment stage.
[RFC 0004](rfc-0004-contextvar-filter.md) defines the optional
`ContextVarFilter` behaviour within that stage.

The following two programs have identical proposed results. The first creates
the bound view before entering the ambient scope:

```python
foo = logger.bind(foo="123")
with log_context(foo="456"):
    foo.info("Duck!")
foo.info("Mallard!")
```

The second creates the same binding inside that scope:

```python
with log_context(foo="456"):
    foo = logger.bind(foo="123")
    foo.info("Duck!")
foo.info("Mallard!")
```

| Binding position | `Duck!` field | `Mallard!` field |
| ---------------- | ------------- | ---------------- |
| Before scope     | `foo="123"`   | `foo="123"`      |
| Inside scope     | `foo="123"`   | `foo="123"`      |

_Table 2: Construction time does not affect precedence._

Per-call `extra={"foo": "789"}` makes that event's value `"789"`. A later call
without `extra` again uses `"123"`. `None` is a value and overrides a lower
layer; it does not delete a key.

Within a layer, the most recent derivation wins. `logger.bind(x=1).bind(x=2)`
binds `x=2`; nested `log_context(x=1)` and `log_context(x=2)` restore the outer
ambient value on exit. Construction time across layers has no meaning.

`unbind("foo")` removes only the bound entry. Inside the preceding scope, the
derived view would emit `foo="456"`; outside, it would omit `foo`. Unbinding
does not change ambient context or create a suppression marker.

This rule follows the ordinary structlog arrangement in which event fields
override bound values, and ambient context fills absent keys.[^3] Its rationale
is explicitness: event facts override selected logger identity, which overrides
implicit execution context.

### Shared logger state and record ownership

`BIND-3` requires every view to hold a reference to the original `FemtoLogger`
and an immutable admitted field map. Names, levels, disabled state, handlers,
filters, propagation, dispatch queues, counters, and shutdown belong to that
logger. Binding does not register a name, create a worker, cache an enabled
decision, or freeze configuration.

The `logger` property exposes that existing logger for configuration and
lifecycle operations. Logging methods and `isEnabledFor()` delegate to its
current state. Retaining a bound view retains its logger; it introduces no
independent shutdown or flush owner. Flushing through `bound.logger` has the
same meaning as flushing through the original reference.

A reusable module or service logger can therefore acquire each request's
ambient fields at emission. Passing a bound view to another task carries its
bound fields, while the receiving task supplies its own ambient context.
Neither task can change the other's bound map through the view.

The producer captures one final native record before asynchronous dispatch.
Formatters never read the view or merge context again. A scope ending before
the worker renders does not change the captured record. Python-to-Rust
ambient-context transfer remains outside this API.

### Logging methods and errors

`BIND-4` gives bound and unbound methods the same arguments, controls,
validation order, and return types. `extra` remains the sole per-call field
mapping. The post-interpolation general signature remains:

```python
def log(self, level, message, /, *args, message_style="%",
        exc_info=None, stack_info=False, extra=None) -> str | None: ...
```

The bound view must not add a separate interpolation implementation. Reuse the
accepted message boundary when that work lands; single-string binding can use
the existing boundary before it. Do not claim `*args` support before the
underlying logger implements it.

Add `extra` to `exception()` on both `FemtoLogger` and `BoundLogger`, including
the Python sentinel wrapper and native entry point. Preserve omitted
`exc_info=True` and explicit falsy overrides. A bound exception call must carry
its bound, ambient, and per-call fields through the same admission path as
`error(..., exc_info=True, extra=...)`.

Invalid explicit fields still raise before the underlying logger's level gate.
Binding validates its stored map once, but each emission must validate the
combined fields. An early `isEnabledFor()` return in the wrapper must not skip
this contract. Unknown logging keywords retain their errors.

The methods retain the logger's existing returned string or `None`; handler
formatter selection does not define a new return value. A returned string does
not prove queue admission or delivery. Bound methods add no new Python object
retention in worker records.

When the separate call-site proposal lands, its capture logic must skip binding
implementation frames and preserve the application's selected caller. Binding
does not make call-site capture a prerequisite for this delivery.

## Compatibility and migration

The new methods and view are additive. Existing `extra` calls and ambient
scopes retain their precedence when no bound fields exist. RFC 0002 owns the
separate typed-value transition and its migration obligations.

Applications should keep stable component identity in bound fields and
request-scoped identity in `log_context()`. Creating a view inside a request
does not persist that request's ambient fields after the scope ends. Use an
explicit binding when passing such identity beyond the request lifetime.

Do not add a `LoggerAdapter` compatibility alias or an alternative mutable
bound-logger implementation. The pre-1.0 package can introduce this small
surface directly. The existing `getLogger()` and `get_logger()` registry
accessors both produce loggers with the same new capability.

## Alternatives considered

- **Ambient fields override bound fields:** useful for overridable defaults,
  but obscures the explicit identity of a selected logger. The chosen order
  lets per-call `extra` override either source deliberately.
- **Last operation wins across layers:** makes construction placement affect
  output and requires order metadata across independent execution contexts.
- **Capture ambient fields at binding:** retains unrelated request state in
  long-lived views and prevents later ambient scopes supplying current data.
- **Mutate bound fields in place:** permits sibling tasks and operations to
  interfere through shared logger references.
- **Per-binding registered loggers:** consumes registry cardinality for data
  that belongs in the record and duplicates runtime ownership.

## Verification obligations

All obligations remain planned. Exercise the actual field merge and bound view;
a standalone map-union demonstration does not verify emitted records.

| Obligation | Requirement and discharge condition                                                                                               | Witness and negative control                                                                                                               |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `BIND-V1`  | `BIND-1`: arbitrary bind/unbind derivations leave parents and siblings unchanged; failed operations are atomic                    | Branch two views, remove a key, and exercise a missing-key failure; shared mutable maps must fail                                          |
| `BIND-V2`  | `BIND-2`: both Table 2 constructions emit the same fields, with per-call overrides and ambient fallback after unbinding           | Run all emissions through a capturing handler; temporal precedence and bind-time ambient capture must fail                                 |
| `BIND-V3`  | `BIND-3`: changing level, disabled state, or handler attachment after binding affects existing views without new registry entries | Reconfigure a real underlying logger; cached configuration or name allocation must fail                                                    |
| `BIND-V4`  | `BIND-4`: ordinary and exception calls share field admission and the existing return contract                                     | Include enabled and below-threshold invalid fields, falsy `exc_info`, and different handler formatters; wrapper short-circuiting must fail |

_Table 3: Binding evidence and non-vacuity controls._

Use generated admitted maps to compare the native merge with right-biased
union, including collisions and replacements that shrink aggregate bytes. The
algebraic property applies to value selection; final admission remains the
separate bounded predicate from RFC 0002.

Integration coverage must combine bound-view creation before and inside a
scope, nested scopes, concurrent tasks, delayed delivery after scope exit,
filter enrichment, and reconfiguration. Explicitly create tasks with distinct
contexts and assert the emitted fields, rather than relying on scheduling
order. An ordinary scope-restoration test alone cannot establish isolation.

Measure repeated emissions from a pre-bound view against equivalent explicit
`extra` calls. Report caller cost and allocation separately from worker I/O. No
reduction in disabled-call work or numerical speedup is promised.

## Open questions and handoff

Maintainer acceptance remains outstanding; the proposed precedence is fixed and
not configurable. The [roadmap](../roadmap.md) allocates the gaps in Table 1. A
receiving execution plan must cite the accepted RFCs 0002 and 0003, carry
`BIND-V1` through `BIND-V4`, and reconcile the actual state of message
interpolation and call-site work before editing shared entry points.

The implementation can proceed in a single-string slice without inventing
support for an unmerged message API. Completion of the combined structured
logging surface must also demonstrate forwarding of whichever message-call
contract has then landed. Approval, implementation, verification, and release
remain separate states.

## Recommendation

Add immutable bound views of existing loggers and resolve fields at emission
with `extra > bound > ambient`. Preserve the existing producer and handler
boundaries, with structured exception calls sharing the same path.

[^1]: Baseline
      [Python emission ordering](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/logger/convenience_methods.rs)
    and [exception wrapper](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/femtologging/_compat.py).
[^2]: [ADR 0007: bounded logger cardinality and shared dispatch](../adrs/adr-0007-bounded-logger-cardinality-and-shared-dispatch.md).
[^3]: structlog's
      [bound logger contract](https://www.structlog.org/en/stable/bound-loggers.html)
    and [context merge implementation](https://www.structlog.org/en/stable/_modules/structlog/contextvars.html#merge_contextvars).
