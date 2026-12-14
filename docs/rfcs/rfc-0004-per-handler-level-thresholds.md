# RFC 0004: Per-handler level thresholds

## Preamble

- **RFC number:** 0004
- **Status:** Accepted — 2026-12-14
- **Created:** 2026-12-10
- **Tracking issue:** [#727](https://github.com/leynos/femtologging/issues/727)
- **Decision records:** [ADR 0014][adr0014] (accepted 2026-12-10), building on
  [ADR 0013][adr0013] (merged), [ADR 0011][adr0011] and [ADR 0007][adr0007].
  The level vocabulary is shared with ADR 0016 ([issue #729][issue729]) and the
  logger-level RFC, RFC 0006.

## Summary

Give each native handler an optional minimum severity, read once by the
producer when it selects handlers for a record. A record below a handler's
threshold never reaches that handler's filter chain, callbacks or queue, while
sibling and ancestor handlers are still considered. The threshold is set at
construction through `dictConfig()`, `fileConfig()`, the native handler
builders and direct Rust configuration. A handler `set_level()` method replaces
it at runtime. The default, `NOTSET`, keeps current routing.

This RFC turns [ADR 0014][adr0014] into an implementation contract. It names
the state owner, the producer seam, the Python surface, the configuration front
ends and the verification obligations. It makes no production change. It was
accepted on 2026-12-14 with decisions 1 to 5 resolved as recorded below, and
[roadmap §3.6](../roadmap.md#36-per-handler-level-thresholds) tracks the
implementation.

## Problem

A logger threshold removes a record from every destination on that logger. An
application that sends diagnostics to a file and alerts to a sink cannot express
"`DEBUG` and above to the file, `ERROR` and above to the alerts sink" on one
logger. A per-handler `LevelFilterBuilder` minimum works for native handlers,
but the threshold then lives in a filter. A wrapped stdlib handler checks its
own level in the Python worker. Neither gives native handlers a first-class
threshold, and `dictConfig()`, `fileConfig()` and the handler builders reject a
handler `level` outright.

## Current state

- **Producer funnel.** [`log_record_with_capture`][producer] applies the logger
  gate, an atomic `Relaxed` load at `logger/producer/mod.rs:91`, then the
  logger filters, formats the message and calls `dispatch_to_handlers`. Handler
  selection runs through [`filter_handlers`][handler-filters], which calls
  `filter_handler_attachment` for each attachment. That function runs
  `apply_filter_chain` and snapshots the record when any attachment has filters.
- **Ancestor routing.** `handle_parent_propagation` calls the parent's
  `dispatch_to_handlers`, so ancestor handlers pass through the same selection.
  No ancestor logger gate is reapplied.[^1][^2]
- **Attachments and queue.** [`HandlerAttachment`][queue] pairs an
  `Arc<dyn FemtoHandlerTrait>` with its filters. [`QueuedRecord`][queue]
  captures the selected handlers at enqueue time, so later changes do not
  reroute it.
- **Handler trait.** [`FemtoHandlerTrait`][handler] has no level accessor. The
  Python `FemtoStreamHandler.handle(logger, level, message)` method calls the
  trait's `handle` directly, bypassing any producer-side check
  ([`stream_handler/mod.rs:106`][stream]).
- **Level type.** [`FemtoLevel`][level] is `#[repr(u8)]`, with `TRACE` to
  `CRITICAL` as 0 to 5, and has no `NOTSET` variant. `FromStr` is
  case-insensitive and accepts `WARNING`. `parse_py` raises `ValueError`, and
  `parse_or_warn` falls back to `INFO`. The `FromPyObject` impl extracts only
  `str`, so an integer or a bool raises `TypeError` today.
- **Builders.** [`CommonBuilder`][common] serves the stream builder and, through
  `FileLikeBuilderState`, the file, rotating and timed-rotating builders. The
  socket and HTTP builders keep their own `filters` fields.
  [`HandlerBuilder`][handler-builder] dispatches `build` and
  `build_with_formatters`.
- **Construction paths.** [`build_runtime_components`][build] builds handlers
  through `build_map`. [`build_handlers`][commit] is a second path, used for
  runtime mutation.
- **Python front ends.** [`_validate_unsupported_features`][config-py] rejects a
  handler `level`. [`_check_unsupported_handler_options`][file-config] rejects
  `formatter` and `level`. `basicConfig()` sets only the root level, through
  [`_set_logger_level`][basic].
- **Stubs.** [`_femtologging_rs.pyi`][stub] types `set_level` on `FemtoLogger`
  only, and `LevelName` omits `NOTSET`. Four native handler classes are `_Any`
  aliases, not classes.
- **Python-backed wrapping.** `py_add_handler` wraps each object in
  `PyHandler`. `PyHandler::new` recognizes native objects through
  `NativeHandlerKind::from_object`, but `is_python_backed` always returns `true`
  ([`py_handler/mod.rs:200`][pyhandler]).
- **Dispatch and visibility.** The dispatcher publishes pool and shard
  references through `ArcSwap` ([`dispatcher/mod.rs`][dispatcher],
  [ADR 0007][adr0007]). The logger level is an `AtomicU8` read with `Relaxed`
  ([`python_api.rs`][pyapi]).

### Discrepancies with ADR 0014

The statements below in [ADR 0014][adr0014] do not match the baseline code. The
design resolves each one, through the accepted decisions where one applies and
through the design otherwise.

- The ADR says Python callers pass "enum values or recognized names". No
  `FemtoLevel` class is registered with the module, and the extractor accepts
  strings only. The `LevelFilterBuilder` doc comments describe a `FemtoLevel`
  instance argument that cannot be received.
- The ADR says `NOTSET` matches CPython. The native type has no `NOTSET`, and
  both `FromStr` and `parse_py` reject it.
- The ADR says raw integers are rejected. Today an integer raises `TypeError`
  from the string extractor, and accepted decision 2 changes that.
- The ADR names `FemtoHandlerTrait` and `CommonBuilder` as reuse points. The
  trait has no level surface, and `CommonBuilder` does not reach socket or HTTP
  builders, so both need additions.

ADR 0014 was accepted on 2026-12-10, before this RFC was reviewed. Its
Outstanding decisions require this RFC to settle the direct-call boundary, the
Python level arguments and the construction APIs, and an acceptance note
records the integer decision in that record.

## Goals and non-goals

- Goals:
  - Each native handler carries one canonical minimum severity, defaulting to
    `NOTSET` (HT-1, HT-5).
  - Every configuration front end and native builder expresses one minimum
    predicate (HT-2).
  - The threshold precedes the handler's filter chain and queue admission on
    direct and ancestor dispatch (HT-3).
  - Explicit filters compose by conjunction, and no filter mirrors the threshold
    (HT-4).
  - A runtime `set_level()` establishes a happens-before edge, so a record
    whose handler selection begins after the call returns on the same thread,
    or after an `Acquire` load that observes the setter's `Release` store on
    another thread, uses the new threshold; an invalid value leaves the
    threshold unchanged (HT-6).
- Non-goals:
  - Incremental configuration, or an atomic update across several handlers.
  - Changing the stdlib adapter's level check or its TRACE convention.
  - Native severity numbers at the Python boundary, arbitrary stdlib numeric
    thresholds, or user-defined levels.
  - HTTP handler classes in `dictConfig()` or INI configuration.
  - Changing the `LevelFilterBuilder` bounds from ADR 0013.
  - Logger-level inheritance, which RFC 0006 owns.

## Proposed design

### Threshold state and its owner

A new module, `rust_extension/src/handler/threshold.rs`, declared from
`handler.rs`, holds the canonical state. Each native handler owns exactly one
`HandlerThreshold`, and no filter keeps a copy.

```rust
//! rust_extension/src/handler/threshold.rs (new module)

use crate::level::threshold::{admission_floor, decode, encode, Threshold};

/// Canonical minimum severity of one native handler.
///
/// `Threshold::NotSet` means the handler sets no threshold of its own.
#[derive(Debug)]
pub(crate) struct HandlerThreshold {
    /// `encode(threshold)`, the slot encoding RFC 0006 defines for loggers.
    raw: AtomicU8,
}

impl HandlerThreshold {
    /// Create the state with the configured threshold.
    pub(crate) const fn new(threshold: Threshold) -> Self { /* encode */ }

    /// Return the current threshold, loaded with `Acquire` ordering.
    pub(crate) fn get(&self) -> Threshold { /* decode */ }

    /// Return whether a record of `level` passes, using one `Acquire` load.
    pub(crate) fn admits(&self, level: FemtoLevel) -> bool {
        level as u8 >= admission_floor(self.raw.load(Ordering::Acquire))
    }

    /// Replace the threshold with a single `Release` store.
    pub(crate) fn set(&self, threshold: Threshold) { /* encode */ }
}
```

`Threshold`, `encode`, `decode`, `admission_floor` and `NOT_SET_BIT` live in
`rust_extension/src/level/threshold.rs`, which RFC 0006 specifies for logger
thresholds. That RFC is not yet merged, so task A must not wait for it: task A
defines this representation, and RFC 0006 adopts it for loggers once accepted.
The representation is a single `u8`: the low bits hold a `FemtoLevel`
discriminant, and a tag bit marks `NOTSET`. `Threshold::Level(level)` encodes
the level's discriminant and clears the tag; `Threshold::NotSet` sets the tag.
`decode` reverses the encoding, and `admission_floor` returns the lowest
severity the slot admits: the encoded level, or `TRACE` for `NOTSET`. Handlers
reuse that module unchanged, so a handler's `NOTSET` and a logger's `NOTSET`
are one value with one encoding. `NOTSET` sets the tag bit, whose admission
floor is `TRACE`, so a `NOTSET` handler admits every record with the same
single comparison as an explicit threshold. `FemtoLevel` keeps its `repr(u8)`
table and gains no `NotSet` variant. The accepted task order makes this module
the first task, so its `Threshold` and encoding helpers exist before the
producer seam in task B consumes them.

Ordering is `Release` on `set` and `Acquire` on `get`. The guarantee HT-6
states is a happens-before edge, not a wall-clock ordering: when an `Acquire`
load on one thread observes the value a `Release` store on another thread
wrote, every write the setter performed before that store is visible to the
loading thread after the load. A load that still reads an older value does not
gain that edge. A single atomic has one modification order, so `Relaxed` would
keep the store and later loads coherent. It would not provide the
happens-before edge for the setter's earlier writes, and the contract needs
that edge for a caller that configures a threshold and then logs from another
thread. The cost is negligible: on x86-64 both operations are plain moves, and
on AArch64 they are `stlr` and `ldar`. Verification must test the
happens-before contract through a concurrency model, not merely assert that a
later store is eventually observed, as the verification obligations below
require. RFC 0006 should use the same pair for the logger level, whose
`Relaxed` loads are at `logger/producer/mod.rs:91`, `:177` and `:200`.

### Producer seam

The check belongs in `filter_handler_attachment`, before `apply_filter_chain`.
Two provided trait methods carry it, so every handler type shares one rule:

```rust
pub trait FemtoHandlerTrait: Send + Sync + Any {
    /// Return this handler's own threshold; the default is `NotSet`.
    fn min_level(&self) -> Threshold {
        Threshold::NotSet
    }

    /// Return whether this handler's threshold admits a record of `level`.
    fn admits_level(&self, level: FemtoLevel) -> bool {
        match self.min_level() {
            Threshold::NotSet => true,
            Threshold::Level(minimum) => level >= minimum,
        }
    }

    // ... existing methods unchanged
}
```

```rust
// logger/producer/handler_filters.rs
fn filter_handler_attachment(
    record: &mut FemtoLogRecord,
    attachment: HandlerAttachment,
    snapshot_required: bool,
    // Per-record map from handler identity to its single accept/reject
    // decision, shared across every attachment of that handler.
    decisions: &mut HandlerDecisions,
) -> Option<Arc<dyn FemtoHandlerTrait>> {
    // The first attachment of a handler reads the threshold once and stores
    // the decision; a later attachment of the same handler, including on an
    // ancestor, reuses it instead of reading the threshold again.
    let handler = &attachment.handler;
    let admitted = decisions
        .admits(handler.as_ref(), || handler.admits_level(record.level()));
    if !admitted {
        // Rejecting before the chain means no callback or enrichment sees a
        // record this handler will never receive.
        return None;
    }
    // ... existing filter chain, snapshot and trace code unchanged
}
```

The position of the check fixes its consequences:

- Rejection skips that handler's filter chain, so callbacks and enrichment do
  not run for it (HT-3).
- Rejection skips snapshotting and queue admission, so no overflow event or drop
  counter changes. An internal trace field may record it. No public counter is
  added.
- The logger gate and logger filters still run first, so the threshold does not
  avoid message construction or exception capture, as ADR 0014 states.
- Only the rejected attachment is skipped. Sibling and ancestor attachments are
  still evaluated.

Native handlers implement `min_level()` by returning `self.threshold.get()`.
`HandlerRecordSnapshot` forwards `min_level()` to the handler it wraps.
`PyHandler` forwards it for objects that `NativeHandlerKind::from_object`
recognizes, so a native handler attached through `add_handler()` keeps its own
threshold. Other Python-backed handlers keep the default `Threshold::NotSet`.
The dispatcher is unchanged, which preserves the publication rules in ADR 0007.

One record must use one threshold decision per handler, even when the same
handler is attached to both a child logger and an ancestor. Child dispatch and
ancestor dispatch each call `filter_handler_attachment`, so a naive
`admits_level` per attachment would read the threshold once per pass, and a
`set_level()` between the two reads could accept the record on one pass and
reject it on the other. To close that gap, dispatch records each handler's
accept/reject decision for the record in a `HandlerDecisions` map keyed by
handler identity, populated the first time it sees that handler, and reuses it
for later attachments of the same handler in the same record's dispatch. The
producer therefore reads one threshold value per handler per record; only the
first attachment of a given handler consults `admits_level`, and ancestor
dispatch reuses that decision rather than reading the threshold again. A record
already selected or queued is unaffected by a later `set_level()`, which is the
same per-record snapshot property the queue already provides.

### Construction paths

`CommonBuilder` gains `pub(crate) level: Threshold`, which defaults to
`Threshold::NotSet`. The socket and HTTP builders gain the same field. Each
public builder gets a `#[must_use]` setter. `Threshold` is `Copy`, so the
setter can be `const`, as [ADR 0011][adr0011] requires for scalar setters.

```rust
impl StreamHandlerBuilder {
    /// Set this handler's own threshold; `Threshold::NotSet` sets none.
    #[must_use]
    pub const fn with_level(mut self, level: Threshold) -> Self {
        self.common.level = level;
        self
    }
}
```

Each `build_inner` passes `HandlerThreshold::new(level)` to the handler
constructor as a separate argument. The file and stream `HandlerConfig` structs
hold worker tuning only, so they do not change. `HandlerBuilder::build` and
`build_handlers` both reach `build_inner`, so both construction paths receive
the threshold with no duplicated logic.

### Python API and stubs

Python input is parsed by `Threshold::parse_py`, the single parser that RFC
0006 places beside `Threshold` and uses for loggers:

```rust
impl Threshold {
    /// Parse a threshold argument from Python.
    pub(crate) fn parse_py(value: &Bound<'_, PyAny>) -> PyResult<Self>
}
```

The accepted inputs follow the shared resolution accepted in decision 2:

- `bool` raises `TypeError`. It is checked before `int`, because `bool` is an
  `int` subclass in Python.
- The integers `0`, `5`, `10`, `20`, `30`, `40` and `50` map to `NOTSET`,
  `TRACE`, `DEBUG`, `INFO`, `WARN`, `ERROR` and `CRITICAL`. Any other integer
  raises `ValueError`.
- Strings match `NOTSET` and the level names case-insensitively, including
  `WARNING`. Any other string raises `ValueError`. No whitespace is trimmed.
- Any other type raises `TypeError`.

The integer `5` means `TRACE` at this boundary, while the native `CRITICAL`
discriminant is also 5. Native numbers never cross the boundary, so the two
meanings never meet.

Handler classes and builders gain the following surface:

- `set_level(level)` parses with `Threshold::parse_py` and then calls
  `threshold.set`. Parsing happens first, so an invalid value leaves the
  threshold unchanged (HT-6).
- `level` is a read-only property. It returns `"NOTSET"` when no threshold is
  set, and the `FemtoLevel::as_str` spelling otherwise.
- Builders gain `with_level(level)`, which parses at call time. `as_dict()`
  emits a `"level"` key only when a threshold is set, so existing dictionaries
  keep their shape.

```python
# ThresholdArg: the alias RFC 0006 defines for logger set_level().


class FemtoStreamHandler:
    @property
    def level(self) -> str: ...
    def set_level(self, level: ThresholdArg) -> None: ...
```

The `_Any` aliases for the four native handler classes become class
declarations. Handlers use the `ThresholdArg` alias that RFC 0006 adds for
logger thresholds, so both accept exactly the same values.

### Direct and dispatched calls

`FemtoHandlerTrait::handle`, and the Python `handle(logger, level, message)`
method, are direct delivery calls and do not consult the threshold. CPython
compares levels in `Logger.callHandlers`, not in `Handler.handle`.[^3]
Threshold routing therefore applies to producer-selected dispatch only.
Decision 1 records this boundary.

## Requirements traceability

| Requirement                        | Satisfied by                                                                                                                                               |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| HT-1 inclusive per-handler minimum | `admits_level` with `>=`; sibling attachments evaluated independently                                                                                      |
| HT-2 one meaning across front ends | `min_level`, `CommonBuilder::level`, `with_level`, `dictConfig()` and `fileConfig()` routes                                                                |
| HT-3 threshold before filters      | Check before `apply_filter_chain`; ancestor routing reaches the same function                                                                              |
| HT-4 one owner, no mirrored filter | `HandlerThreshold` only; explicit filters unchanged and composed by conjunction                                                                            |
| HT-5 omission and invalid input    | `NOTSET` default; validation during translation, before live state changes                                                                                 |
| HT-6 runtime visibility            | `Release`/`Acquire` happens-before between set and a later observing load, proven by a concurrency model; `QueuedRecord` keeps routing; parse before store |

_Table 1: HT-1 to HT-6 from ADR 0014 and the design elements that meet them._

## Verification obligations

These are release gates for the implementation, not results claimed here.

- **Parser:** a fixed table covers every accepted spelling and rejected class.
  Negative controls include `1` to `4`, `6` to `9`, `15`, `55`, `True`,
  `False`, a misspelt name such as `WARNIN`, and a padded `" NOTSET"`. The
  parser never calls `parse_or_warn`, whose fallback to `INFO` would violate
  HT-5. A `proptest` property covers generated strings, integers and other
  `PyAny` inputs to check that every accepted value round-trips through
  `encode`/`decode` and every rejected value raises the documented exception
  class, so the table is not the only evidence.
- **Threshold ordering:** a `proptest` property checks that `admits_level` is
  monotonic over the whole native severity domain: a handler that admits one
  level admits every higher level, and `NOTSET` admits every native severity.
  This generalizes the comparison beyond the enumerated matrix, which is
  exhaustive only for its finite severity/threshold combinations.
- **Severity matrix:** six record severities cross seven threshold states,
  `NOTSET` and the six levels. All 42 combinations are enumerated, so the
  matrix is exhaustive over that finite domain: each case admits a record
  exactly when its severity is at or above the threshold, which covers every
  HT-1 boundary.
- **Rejection before side effects:** a filter that records its calls is not
  invoked for a rejected record, a rejected handler's callback is not invoked,
  and no enrichment reaches a sibling that accepts the record.
- **Routing:** one logger with a `DEBUG` handler and an `ERROR` handler delivers
  an `INFO` record only to the first. A handler on an ancestor with `ERROR`
  receives a child's `ERROR` record but not its `INFO` record, and the parent's
  logger level is not reapplied.
- **Negative controls:** a build that moves the check after the callbacks must
  fail the ordering test. A build that gates the logger instead must fail the
  two-destination test.
- **Shared handler:** one handler attached to two loggers observes a single
  `set_level()` on both routes. A handler attached to both a child logger and
  its ancestor uses one threshold decision for a record across both passes: a
  test forces a `set_level()` between the child and ancestor passes and
  confirms the record is admitted or rejected consistently, not routed to the
  handler on one pass and dropped on the other.
- **Concurrency:** a `set_level()` racing with emission. Each record is admitted
  or rejected under one value read, and no record sees a torn value. The test
  must demonstrate the HT-6 happens-before contract: a value written before the
  setter's `Release` store is visible to a thread whose `Acquire` load reads
  that store, and no test may assume a merely later-started load observes the
  store without that edge. A model is required, not optional. Prefer the
  `--cfg loom` model the harness in `rust_extension/src/sync/mod.rs` hosts. If
  the current harness cannot express this edge, extend the harness, or add an
  equivalent bounded model under whichever concurrency explorer the repository
  supports, so the happens-before edge is checked rather than assumed. A stress
  test alone does not meet this obligation; if one is added, it supplements the
  model and states that it cannot prove the absence of a stale read.
- **Unchanged behaviour:** existing snapshot and queue-drop tests pass
  unmodified, and a threshold rejection changes no drop counter.
- **Failure isolation:** seed a working configuration, submit each invalid
  configuration and `set_level()` argument, then emit and drain through the
  original handlers. Routing must be unchanged.
- **Python:** pytest-bdd scenarios cross `dictConfig()`, `fileConfig()`, direct
  builders and `set_level()`, and assert drained output. `make typecheck` must
  pass with the class stubs.
- **Cost:** benchmarks measure an omitted threshold, an enabled threshold, a
  rejected destination and fan-out, with identical build and queue settings for
  baseline and candidate, under the [benchmarking design][bench] gates. No
  performance gain is asserted.

## Compatibility and migration

- Configurations without a handler `level` route exactly as before (HT-5).
- A handler `level` currently fails with `ValueError`. After this change it is
  accepted, and the release notes must record that as a behaviour change.
- The shared parser changes two logger-facing behaviours, which RFC 0006 records
  in its own migration section. `set_level(20)` currently raises `TypeError`,
  and `NOTSET` is currently rejected. Both become accepted.
- A handler `level` and an explicit `LevelFilterBuilder` minimum intersect, so a
  record must satisfy both. An empty intersection is valid configuration, as
  ADR 0013 and ADR 0014 state. Configuration tooling documents the intersection
  and does not rewrite the filter chain.
- Wrapped stdlib handlers keep their level check in
  [`adapter.py`][adapter]. Direct `handle` calls are unchanged.
- The users' guide and the picologging migration guide are updated after the
  feature ships, with examples that pass through the documentation-example
  harness. No executable example enters those guides before then.

## Implementation dependencies

The tasks below are in dependency order. The letters are local to this RFC and
are not roadmap numbers. Roadmap step
[§3.6](../roadmap.md#36-per-handler-level-thresholds) carries the corresponding
tasks 3.6.1 to 3.6.7: task A is [#779][t1], task B is [#780][t2], task C is
[#781][t3], task D is [#782][t4], task E is [#783][t5], task F is [#784][t6]
and task G is [#785][t7].

| Task | Content under this RFC                                                                                                            | Depends on                    |
| ---- | --------------------------------------------------------------------------------------------------------------------------------- | ----------------------------- |
| A    | Shared threshold parser in `level/threshold.rs`, with its parser table                                                            | —                             |
| B    | `HandlerThreshold`, `min_level`, `admits_level`, the producer check, snapshot and `PyHandler` forwarding; no public configuration | A (the `Threshold` type)      |
| C    | `level` fields and `const` setters on the stream, file-like, socket and HTTP builders; `build_inner` plumbing                     | B                             |
| D    | Python `set_level`, `level` property, builder `with_level`, `as_dict` and class stubs                                             | A, B, C                       |
| E    | `dictConfig()` and `fileConfig()` routes with validation before live replacement; `basicConfig()` unchanged                       | A, C, D                       |
| F    | Verification matrix: severity and ordering tests, negative controls, concurrency, pytest-bdd                                      | B to E; Rust tests start at B |
| G    | Benchmark evidence, release notes, and guide examples through the harness                                                         | F                             |

_Table 2: Accepted task order for the per-handler threshold._

Task B consumes the `Threshold` type and encoding helpers that task A adds, so
A must land its shared definitions first. Once that type exists, B's
producer-seam work can proceed without waiting for A's full parser table. Tasks
B and C then run in sequence, because the builder plumbing in C needs the
`HandlerThreshold` B introduces. Task E follows D, because the `dictConfig()`
and `fileConfig()` routes set a handler `level` through the Python builder
`with_level` method that task D adds, so the routes cannot be wired before that
setter exists. Task G must not be marked complete on the strength of this
design alone.

## Alternatives considered

- **Hidden level filter.** Rejected by ADR 0014. A generated filter needs
  reserved identity, ordering and replacement rules, and it creates a second
  representation that can drift from the handler.
- **Threshold on the logger attachment.** Rejected. `HandlerAttachment` belongs
  to one logger, so a shared handler would need one threshold per attachment and
  `set_level()` would update every attachment. HT-4 requires one owner.
- **Check in the handler worker.** Rejected by ADR 0014. It spends queue
  capacity on ineligible records, runs callbacks before the decision, and lets
  a later mutation reroute a queued record.
- **Mutex-guarded threshold.** Rejected. One atomic word gives the same
  visibility without a lock on the producer path.
- **A `NotSet` variant of `FemtoLevel`.** Rejected. `NOTSET` is not a record
  severity, and ADR 0016 keeps it invalid as an emitted level.
- **Names only at the Python boundary.** Rejected under the shared resolution.
  `basicConfig()` already converts stdlib integers through
  `logging.getLevelName`, so accepting them here is consistent.
- **Native integers at the Python boundary.** Rejected. Native `WARN` is 3 and
  stdlib `WARNING` is 30, and native `TRACE` is 0 where stdlib `NOTSET` is 0.

## Accepted decisions

These decisions were outstanding when the RFC was proposed. Acceptance on
2026-12-14 adopted each recommendation as written.

1. **Direct `handle` contract.** Adopted. The Rust `handle` and the Python
   `FemtoStreamHandler.handle` method bypass the threshold and stay
   unthresholded delivery primitives, matching CPython, where `Handler.handle`
   performs no level comparison. Gating applies only to producer-selected
   dispatch.
2. **Stdlib integers at the Python boundary (shared with RFC 0006).** Adopted.
   The names and the integers `0`, `5`, `10`, `20`, `30`, `40` and `50` are
   accepted, with `5` as `TRACE` by femtologging's extension. Other integers
   raise `ValueError`, `bool` raises `TypeError`, and read-back stays a
   canonical string. ADR 0014 and ADR 0016 reject raw integer levels as
   originally drafted; an acceptance note in ADR 0014 records this superseding
   decision, and RFC 0006 must settle the same question identically.
3. **Memory ordering (shared with RFC 0006).** Adopted. `Release` on `set` and
   `Acquire` on `get`, giving the happens-before edge HT-6 states: an `Acquire`
   load that observes the setter's `Release` store sees everything written
   before it. RFC 0006 receives the same instruction, which moves its
   logger-level loads off `Relaxed`.
4. **Storage owner and trait surface.** Adopted. The native handler stores the
   threshold through `HandlerThreshold` and exposes it through
   `FemtoHandlerTrait::min_level`, defaulting to `Threshold::NotSet`. It is not
   stored on `HandlerAttachment`. Verification must show that the pyclass
   object, the registry entry and every `PyHandler` wrapper observe one
   `set_level()`.
5. **Rejection telemetry.** Adopted. Rejection is recorded only in the internal
   `femtologging::internal` trace, under a bounded label. No public counter is
   added, and the drop counters are unchanged.

## Recommendation

This RFC is accepted, with decisions 1 to 5 settled above. Implementation
starts with tasks A and B, which establish the shared parser and the producer
seam that every later task depends on, and these map to roadmap tasks 3.6.1 and
3.6.2. `dictConfig()` and `fileConfig()` are not extended until the parser and
builder surface exist, so that invalid configuration cannot reach live state.
The decision shared with RFC 0006 on stdlib integer levels must stay identical
in both documents.

[adr0007]: ../adrs/adr-0007-bounded-logger-cardinality-and-shared-dispatch.md
[t1]: https://github.com/leynos/femtologging/issues/779
[t2]: https://github.com/leynos/femtologging/issues/780
[t3]: https://github.com/leynos/femtologging/issues/781
[t4]: https://github.com/leynos/femtologging/issues/782
[t5]: https://github.com/leynos/femtologging/issues/783
[t6]: https://github.com/leynos/femtologging/issues/784
[t7]: https://github.com/leynos/femtologging/issues/785
[adr0011]: ../adrs/adr-0011-builder-setter-const-contract.md
[adr0013]: ../adrs/adr-0013-level-filter-severity-bounds.md
[adr0014]: ../adrs/adr-0014-per-handler-level-thresholds.md
[issue729]: https://github.com/leynos/femtologging/issues/729
[bench]: ../benchmarking-and-optimization-design.md#111-regression-gates
[producer]: ../../rust_extension/src/logger/producer/mod.rs
[handler-filters]: ../../rust_extension/src/logger/producer/handler_filters.rs
[queue]: ../../rust_extension/src/logger/queue.rs
[handler]: ../../rust_extension/src/handler.rs
[stream]: ../../rust_extension/src/stream_handler/mod.rs
[level]: ../../rust_extension/src/level.rs
[common]: ../../rust_extension/src/handlers/common/mod.rs
[handler-builder]: ../../rust_extension/src/config/handler_builder.rs
[build]: ../../rust_extension/src/config/build.rs
[commit]: ../../rust_extension/src/config/runtime_mutation/commit.rs
[pyhandler]: ../../rust_extension/src/logger/py_handler/mod.rs
[pyapi]: ../../rust_extension/src/logger/python_api.rs
[dispatcher]: ../../rust_extension/src/logger/dispatcher/mod.rs
[config-py]: ../../femtologging/config.py
[file-config]: ../../femtologging/file_config.py
[basic]: ../../femtologging/_basic_config.py
[stub]: ../../femtologging/_femtologging_rs.pyi
[adapter]: ../../femtologging/adapter.py

[^1]: [CPython 3.13.0 logging implementation](https://github.com/python/cpython/blob/v3.13.0/Lib/logging/__init__.py),
    `Logger.callHandlers`, which compares each handler's level with the record
    before calling it, including handlers on ancestors.

[^2]: [picologging 0.9.3 logger implementation](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx),
    `Logger_logAndHandle`, which applies the same per-handler comparison. These
    are semantic reference points, not claims of complete API equivalence.

[^3]: [CPython 3.13.0 logging implementation](https://github.com/python/cpython/blob/v3.13.0/Lib/logging/__init__.py),
    `Handler.handle`, which applies filters and emits without a level
    comparison.
