# Architectural decision record (ADR) 0013: level filter severity bounds

## Status

Accepted — 2026-12-01: add an optional minimum bound to `LevelFilterBuilder`,
forming an inclusive severity band with the existing maximum bound.

## Date

2026-12-01.

## Context and problem statement

`LevelFilterBuilder` accepted records at or below a single `max_level`. That
expresses a quiet sink, but not an alerts sink: a handler that should receive
`ERROR` and `CRITICAL` only. CPython `logging` and picologging express that
per-handler threshold with `Handler.setLevel()`, which femtologging does not
support; [issue #727][thresholds] assesses first-class per-handler thresholds.

Before this decision the only routes were to raise the logger's level, which
also silences every other handler on that logger, to wrap a standard-library
handler, or to install a callback filter for what is a simple level bound.

## Decision drivers

- Express an "at or above" threshold declaratively on a handler or logger
  filter.
- Preserve the existing at-or-below semantics of `with_max_level`.
- Reject impossible bounds when the builder is built rather than silently
  accepting no records.
- Serialize both bounds through `as_dict()` so a configuration can report
  which bounds are set.

## Options considered

### Raise the logger level

Rejected: the logger level gates every handler attached to that logger, so an
alerts concern would silently narrow a debug or audit handler on the same
logger.

### Wrap a standard-library handler

Rejected as the general answer: `StdlibHandlerAdapter` preserves a wrapped
handler's own level, but the alerts destination need not be a standard-library
handler, and the adapter carries more machinery than a level bound.

### Install a callback filter

Workable but indirect: `PythonCallbackFilterBuilder` can reject everything below
`ERROR`, and remains the general route when the rule is not a simple level
bound. It requires Python code for a rule the configuration format can express.

### Add an optional minimum bound to the builder

Selected: `with_min_level(level)` accepts records at or above the level, the
two optional bounds form an inclusive band, and invalid combinations fail at
build time.

### Add a per-handler level field instead

Out of scope here: [issue #727][thresholds] assesses per-handler thresholds
against the picologging and CPython baselines. If that work lands, this filter
may be subsumed by a handler `level` field. It remains useful either way as the
declarative filter, and any superseding decision must say so in its own ADR.

## Decision

In the context of a handler that should receive only severe records, facing
CPython and picologging expressing that threshold with `Handler.setLevel()`,
this decision adds an optional minimum bound to `LevelFilterBuilder` and
`LevelFilter` so that both bounds accept the inclusive severity band, accepting
that the bound lives on a filter attached to a logger or handler rather than on
the handler itself.

- `with_min_level(level)` accepts records at or above `level`.
- `with_max_level(level)` keeps its existing at-or-below semantics.
- Setting both bounds accepts the inclusive band between them.
- `build_inner` fails when neither bound is set, or when `min_level` is more
  severe than `max_level`. Both are `InvalidConfig` errors, surfaced as
  `ValueError` in Python.
- `as_dict()` emits `min_level` and `max_level` when they are set.

## Consequences

- The alerts case no longer needs a raised logger level, a wrapped handler, or
  a callback filter.
- Impossible configurations fail when the builder is built, not when the first
  record is offered.
- Declarative `dictConfig()` filter entries are unchanged; this decision does
  not add bound-key parsing to that schema.
- Named cases pin the alerts, band, missing-bound and inverted-band examples;
  two `proptest` properties sample the accept rule and build-success condition,
  a deterministic test checks all 49 optional bound pairs and all 294
  pair/level combinations, and `tests/test_filters.py` carries the Python named
  cases, the serialized form, a `hypothesis` property and an exhaustive pair
  check.
- A future per-handler threshold may supersede this filter; its ADR must record
  that supersession.

## References

- [Assess and design per-handler level thresholds #727][thresholds]
- [Filter and enrich records](../users-guide.md#filter-and-enrich-records)
- [Level filter bounds](../v0-2-0-migration-guide.md#22-adopt-the-new-features)
- [Level filter severity bounds](../developers-guide.md#level-filter-severity-bounds)

[thresholds]: https://github.com/leynos/femtologging/issues/727
