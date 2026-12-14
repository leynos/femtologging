# Architectural decision record (ADR) 0014: per-handler level thresholds

## Status

Accepted — 2026-12-10, as revised that day. This record decides
[issue #727][issue]; it does not itself authorize runtime implementation.
[RFC 0004][rfc0004] is the RFC that this acceptance authorizes. Phase 3 roadmap
entries and dependent issues follow acceptance of that RFC, not merely
publication of either draft.

## Date

2026-12-01.

## Context and problem statement

One logger must be able to send diagnostic records to a file while sending only
errors and critical events to an alerts sink. Raising the logger threshold
removes lower-severity records from both destinations. A handler threshold must
therefore be independent of the logger threshold.

At baseline `161cf13973ed256d4a87a069906c383bc48f5ac5`,
`femtologging/config.py` rejects handler `level` in
`_validate_unsupported_features`; `file_config.py` rejects the same option in
`_check_unsupported_handler_options`. `LevelFilterBuilder.with_max_level`
implements an upper bound, not a minimum severity. The [user's guide][users]
describes this limitation. The merged [migration guide][migration] explains why
moving a handler threshold onto its logger changes sibling destinations.

There is already a supported exception: `StdlibHandlerAdapter.handle_record`
checks the wrapped Python handler's level after converting native levels to
stdlib numbers. That check runs during Python-backed worker dispatch. This
proposal does not move or remove it.

The native producer already evaluates configured handler filter chains through
`logger/producer/handler_filters.rs::filter_handler_attachment`, including
ancestor dispatch. Accepted handlers receive record snapshots when filter
chains exist. The accepted handler-filter addendum to [ADR-0003][filters]
requires producer evaluation, ordered enrichment, and independent snapshots. A
threshold must preserve these contracts.

CPython 3.13.0 `Logger.callHandlers` and picologging 0.9.3
`Logger_logAndHandle` compare each record's severity with each handler's
threshold before calling that handler, including handlers on ancestors. Neither
traversal reapplies ancestor logger thresholds.[^1][^2] These are semantic
reference points, not claims of complete API equivalence.

## Decision drivers

- Configure independent destinations without suppressing their siblings.
- Decide native handler eligibility before the logging call returns.
- Keep configured callback filters and their side effects on the producer.
- Give all supported configuration front ends one threshold meaning.
- Keep native level numbers distinct from stdlib severity numbers.
- Match CPython handler semantics, including `NOTSET` as the default and a
  mutable threshold, using the same vocabulary as logger thresholds (ADR 0016,
  issue #729).
- Preserve the existing queue, delivery, and adapter contracts.

## Proposed direction

Adopt a first-class, configuration-time minimum level on native handlers.
Represent an absent threshold as no additional restriction. Check it on the
producer before that handler's configured filter chain and before dispatcher
queue admission. Rejecting one handler must not prevent sibling or ancestor
handlers from being considered.

The effective predicate is the conjunction of the originating logger's gate,
this handler's minimum, and this handler's filters. A handler threshold cannot
resurrect a record rejected by the originating logger. Threshold rejection
skips that handler's callbacks and produces no queue-overflow event. It does
not promise that message construction, logger filters, or exception capture
were avoided.

Store one canonical threshold per built handler. Do not retain both a hidden
minimum filter and a field that can drift apart. Explicit level filters remain
independent predicates: a handler minimum of `ERROR` combined with an explicit
maximum filter of `WARN` deliberately accepts nothing. No option wins by
precedence. Configuration tooling must document this intersection; it must not
silently rewrite or reorder the user's filter chain.

Thresholds can be set at construction, by full configuration replacement, and
at runtime through a handler `set_level()` method, matching CPython's mutable
`Handler.setLevel()`. The producer reads a handler's threshold once per record,
when it selects handlers for that record; when the same handler is attached to
more than one logger in a record's dispatch chain, all its attachments share
that one decision, so a `set_level()` between a child pass and an ancestor pass
cannot route the same record inconsistently. A record already selected or
queued keeps that routing. The visibility guarantee is a happens-before edge,
not a wall-clock one: a record whose selection starts after `set_level()`
returns on the same thread uses the new value, and on another thread it uses
the new value once an `Acquire` load observes the `Release` store that
`set_level()` performed. A load that still reads an older value does not gain
that edge. This is the visibility guarantee that ADR 0016 requires of logger
`set_level()`, and the RFC must specify the ordering and a model that checks
it. A shared handler has one threshold, whichever loggers it is attached to.
Incremental configuration and a cross-handler atomic update remain out of
scope; CPython offers neither.

## Scope and requirements

### Functional requirements

- **HT-1:** The same logger can deliver `DEBUG` and above to one handler and
  `ERROR` and above to another, with inclusive boundaries.
- **HT-2:** `dictConfig`, `fileConfig`, every native `*HandlerBuilder`, and
  direct Rust handler configuration express the same minimum predicate.
- **HT-3:** Thresholds precede configured handler filters on direct and
  ancestor dispatch. Existing enrichment and snapshot order remains intact.
- **HT-4:** Explicit filters compose by conjunction; threshold state has one
  runtime owner and is not mirrored in a synthetic filter.
- **HT-5:** Omission preserves current routing. Invalid configuration fails
  before replacing the active runtime configuration.
- **HT-6:** A runtime `set_level()` applies to every record whose handler
  selection starts after the call returns on the same thread, or, on another
  thread, once an `Acquire` load observes the setter's `Release` store. Queued
  records keep their routing, and an invalid level leaves the threshold
  unchanged.

### Technical requirements

The RFC must name the owner, construction paths, and producer access seam for
this canonical state. It must cover the file and stream `HandlerConfig` types
separately, plus socket and HTTP configuration, rotating handlers, Python
bindings, serialization, and type stubs. `CommonBuilder`, `HandlerBuilder`,
`FemtoHandlerTrait`, and the existing handler-selection function are reuse
points; a new general filtering subsystem is unnecessary.

Direct Rust `handle` calls and calls routed through the dispatcher must have
explicitly distinguished contracts. The dispatcher must carry its producer
selection forward rather than repeat a mutable decision in a worker. Queue
saturation and emission failure remain separate from eligibility; a synchronous
logging return value is not a delivery receipt.

HTTP thresholds belong in the builder and Rust surface. Adding an HTTP class to
dictionary or INI configuration is outside this decision. The RFC must preserve
those existing front-end limits rather than imply universal handler class
support.

### Level-number semantics

Native record numbers remain `TRACE=0`, `DEBUG=1`, `INFO=2`, `WARN=3`,
`ERROR=4`, and `CRITICAL=5`. The selected public threshold syntax uses native
`FemtoLevel` values in Rust and enum values or recognized names in Python.
Dictionary and INI configuration use names. `WARNING` aliases `WARN`. Raw
integers are rejected rather than guessed to be native or stdlib values; ADR
0016 applies the same rule to loggers.

`NOTSET` means that the handler sets no threshold of its own, and it is the
default when `level` is omitted, as in CPython. A handler has no parent to
inherit from, so `NOTSET` admits every record that the logger gate passed. ADR
0016 gives a logger's `NOTSET` the same meaning; there, a logger without a
threshold of its own resolves its parent's. `NOTSET` is not a record severity.
A handler exposes its configured threshold as a canonical string, `NOTSET`
included, matching the logger `level` property. `TRACE` is the minimum native
severity and therefore also accepts every native record, but remains a concrete
severity.

The existing outbound stdlib adapter translates native numbers to stdlib
numbers: `DEBUG` to 10, `INFO` to 20, `WARN` to 30, `ERROR` to 40, and
`CRITICAL` to 50. Its TRACE convention remains 5. This translation must not be
applied to native record storage or serialization. Arbitrary stdlib numeric
thresholds and user-defined severity levels are out of scope.

## Options considered

### Retain logger-only thresholds

Rejected. Moving the gate onto the logger changes every destination and fails
HT-1. Wrapping a stdlib handler remains a working migration option, but does
not supply native configuration parity.

### Translate handler levels into hidden level filters

Rejected as the public model. It reuses predicate evaluation, but a generated
filter needs reserved identity, ordering, serialization, and replacement rules.
An explicit field expresses the independent threshold directly and avoids a
second representation that can disagree with it. Ordinary level filters remain
useful for bands and deliberately ordered filtering.

### Check thresholds in handler workers

Rejected for native configuration. This consumes dispatcher capacity for
ineligible handlers and runs configured handler callbacks before learning that
the threshold rejects the record. It also makes later mutation capable of
changing an already queued record's routing. The existing wrapped stdlib
handler check remains an explicitly separate interoperability boundary.

### Configuration-time thresholds only

Rejected. An earlier draft deferred runtime mutation to avoid a new concurrency
contract. That contract is small: the threshold is one atomic value read once
per record at handler selection, so in-flight and queued records are unaffected
by a later change. Deferring it would leave handlers unlike CPython's and
unlike femtologging's own mutable logger thresholds.

## Relationship to pull request #740

[PR #740][interim] merged on 2026-12-02 and is recorded as ADR 0013. It adds
inclusive minimum and maximum level-filter bounds and rejects an inverted band
within a single filter. It was not part of the baseline inspected here.

This decision supersedes the need to use a minimum filter solely to express a
native handler's minimum threshold, once the threshold implementation ships. It
does not supersede or remove `LevelFilterBuilder.with_min_level`: explicit
bands and ordered filter use remain valid. A band invalid within one filter
remains an error; an empty intersection of independent valid predicates is a
valid configuration. #740 is not a prerequisite for storing a first-class
threshold. The RFC must use its merged APIs.

## Consequences and validation obligations

Every considered handler adds a producer-side comparison. No performance gain
is asserted. The RFC must specify measurements for omitted thresholds, enabled
thresholds, rejected destinations, and fan-out, with the baseline and candidate
using identical build and queue settings.

Verification must cover the finite native severity matrix, rejection before
callback side effects, sibling independence, ancestor routing, a shared
handler, a concurrency model for `set_level()` racing with emission that checks
the HT-6 happens-before edge, unchanged snapshots, and unchanged queue-drop
accounting. Invalid inputs must leave active routing intact. A negative control
that moves the gate after callbacks must fail the ordering check; one that
gates the logger instead must fail the two-destination case. These are future
implementation obligations, not checks passed by this documentation change.

## Migration plan and acceptance sequence

1. Review and accept this ADR, resolving first-class state versus filter sugar
   and runtime mutability.
2. Write and accept an RFC defining APIs, state ownership, dispatch ordering,
   validation, compatibility boundaries, and verification obligations.
3. Add a phase 3 roadmap step and file implementation tasks with dependencies.
   Sequence shared state and producer selection before configuration adapters,
   and require parity, migration documentation, and performance evidence before
   declaring the feature complete. Do not mark implementation tasks complete
   merely because the design is accepted.
4. Merge the accepted ADR and RFC and record the filed tasks on #727. Only then
   does the design issue meet its acceptance criteria. Production work occurs
   in separate pull requests.

## Baseline reconciliation after rebase

The 2026-12-01 rebase incorporates #718 and #710 at
`161cf13973ed256d4a87a069906c383bc48f5ac5`. The migration guide is now part of
the baseline, so its reference is local rather than a draft-branch link.

The future implementation must preserve the safe, fork-aware dispatcher
publication in [ADR-0007][dispatcher]: pool and shard references use `ArcSwap`,
and startup failure returns `DispatcherError`. Adding threshold state must not
restore raw-pointer publication, add a lock to pool or shard publication, or
turn resource refusal into a panic. The producer selection seam remains the
appropriate place for the new check; the threshold decision does not require
changing dispatcher publication.

The stricter Rust lint baseline and builder requirements in
[ADR-0011][builders] apply to the future implementation and its tests.
`FemtoLevel::as_str` remains the canonical spelling table; threshold parsing
must use the fallible `FromStr` or `parse_py` path, not `parse_or_warn`, whose
fallback to `INFO` would violate HT-5. No runtime change or new dependency is
needed for this documentation reconciliation. Rebasing did not change the
decision, which was accepted later, on 2026-12-10.

## Outstanding decisions

Maintainers accepted this direction and scope on 2026-12-10.
[RFC 0004][rfc0004] must resolve the exact direct-call boundary and
construction APIs before roadmap work is authorized. This record and ADR 0016
both reject raw integer levels and report thresholds as strings, unlike
CPython. Whether Python callers may pass and receive stdlib integer constants
such as `logging.INFO` is one shared question, which both RFCs must settle the
same way. Neither a draft PR nor an automated review constitutes that
acceptance.

## Addendum — 2026-12-14: RFC 0004 acceptance

[RFC 0004][rfc0004] was accepted on 2026-12-14, completing the second step of
the acceptance sequence above. Its decisions keep direct `handle` calls
unthresholded, store the threshold in one `HandlerThreshold` per native handler
behind `FemtoHandlerTrait::min_level`, and use `Release`/`Acquire` ordering to
give HT-6 its happens-before edge. The third step is also taken: roadmap step
[§3.6][roadmap] tracks the implementation, and issues #779 to #785 carry its
tasks. This record and the RFC merge together as the fourth step, after which
[#727][issue] records the filed tasks and meets its acceptance criteria.
Production work stays in those separate issues.

This addendum also supersedes the raw-integer rule as it applies to handler
thresholds. RFC 0004 accepts the stdlib integer constants `0`, `5`, `10`, `20`,
`30`, `40` and `50` alongside the names, mapping `5` to `TRACE` as a
femtologging extension, while every other integer raises `ValueError` and read
back stays a canonical string. ADR 0016 and RFC 0006 settle the same question
for logger thresholds, and the two documents must agree. Automatic enumeration
of stdlib numbers and user-defined levels remain out of scope.

[issue]: https://github.com/leynos/femtologging/issues/727
[rfc0004]: ../rfcs/rfc-0004-per-handler-level-thresholds.md
[roadmap]: ../roadmap.md#36-per-handler-level-thresholds
[migration]: ../picologging-migration-guide.md
[users]: ../users-guide.md
[filters]: adr-0003-python-stdlib-filter-parity.md
[interim]: https://github.com/leynos/femtologging/pull/740
[dispatcher]: adr-0007-bounded-logger-cardinality-and-shared-dispatch.md
[builders]: adr-0011-builder-setter-const-contract.md

[^1]: [CPython 3.13.0 logging implementation](https://github.com/python/cpython/blob/v3.13.0/Lib/logging/__init__.py),
    `Logger.callHandlers`.

[^2]: [picologging 0.9.3 logger implementation](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx),
    `Logger_logAndHandle`.
