# RFC 0006: Level inheritance and effective levels

## Preamble

- **RFC number:** 0006
- **Status:** Proposed
- **Created:** 2026-12-10
- **Tracking issue:** [#729](https://github.com/leynos/femtologging/issues/729)
- **Decision records:** [ADR 0016][adr0016] (accepted 2026-12-10), with
  [ADR 0014][adr0014] (handler thresholds), [ADR 0007][adr0007] (registry
  cardinality), and the two ADRs numbered 0011: [lock release][adr0011-locks]
  and [builder setters][adr0011-builders].

## Summary

Make logger thresholds inherit by default, as CPython and picologging do. A
logger's configured threshold is either explicit or `NOTSET`. `NOTSET` means
that the logger has no threshold of its own and takes its nearest explicit
ancestor's threshold. The root logger starts at `WARN`; every other new logger
starts at `NOTSET`.

Each registered logger also keeps an effective threshold, maintained whenever a
configured value changes. Admission therefore stays one atomic load and one
comparison. Changes propagate to inheriting descendants under the manager write
lock, and the cardinality bound of [ADR 0007][adr0007] limits the walk.

This RFC resolves LI-1 to LI-5 of [ADR 0016][adr0016]. It makes no production
change.

## Problem

Femtologging gives every logger its own `INFO` threshold. A namespace cannot be
configured once: each logger must be named, and a logger created later does not
follow its namespace. CPython[^1] and picologging[^2] inherit the level from
the parent. Code migrating from either library behaves differently, with no
error to signal the change. The [picologging migration guide][pico-levels]
records this in section 8.

## Current state

- **Levels.** [`FemtoLevel`][level] has six record severities and no `NOTSET`.
  Its `#[repr(u8)]` makes raw `0` mean `TRACE`. `FromStr` accepts `WARN` and
  `WARNING`. `FromPyObject` extracts a `str` only, so an integer raises
  `TypeError`.
- **Storage.** Each logger holds `level: Arc<AtomicU8>`, created at
  `DEFAULT_LOGGER_LEVEL` (`INFO`) ([`logger/mod.rs`][logger-mod],
  [`worker.rs`][worker]). Admission loads it with `Relaxed` in
  [`producer/mod.rs`][producer]. Nothing reads a parent.
- **Setter.** [`set_level`][python-api] stores with `Relaxed`. With
  `log-compat`, [`update_logger_level`][max-level] widens the facade maximum
  first, under `MAX_LEVEL_UPDATE_LOCK`. No `getEffectiveLevel()` exists.
- **Parents and propagation.** A parent is derived from the dotted name, and
  `get_logger` creates missing ancestors under the manager write lock. Parent
  propagation calls `dispatch_to_handlers`, so an ancestor's threshold never
  gates a propagated record ([`producer/mod.rs`][producer],
  `handle_parent_propagation`).
- **Registry.** [`MANAGER`][registry] guards the logger map and runtime state.
  `LOGGER_LEVEL_INDEX` maps names to the same `Arc<AtomicU8>`, so the
  Python-free bridges read live values. There is no child index. The cap,
  [`MAX_LOGGERS`][capacity], is 10,000 named loggers, with `root` exempt.
- **Rust bridges.** The `log` bridge answers `DEFAULT_LOGGER_LEVEL` for an
  absent target that fits, and root's level otherwise. Its `enabled()` says it
  does not inherit. The facade maximum includes `DEFAULT_LOGGER_LEVEL` as a
  floor ([`log_compat/mod.rs`][log-compat], [`max_level.rs`][max-level]). The
  tracing bridge uses `is_enabled_for` ([`tracing_compat/mod.rs`][tracing]).
- **Configuration.** `prepare_logger_plan` applies `with_default_level()` to
  every configured logger without a level, not only root ([`build.rs`][build],
  line 287). `apply_logger_plan` applies a level only when present, and clears
  `disabled` for each named logger ([`manager/configuration.rs`][config]).
- **Runtime mutation.** `LoggerScalarMutation.level` is applied through
  [`commit.rs`][commit].
- **Python surface.** The [stub][stub] has no `NOTSET` in `LevelName` or
  `LevelArg`, no `getEffectiveLevel`, and no `ConfigBuilder` or
  `LoggerConfigBuilder` entries. [`_basic_config.py`][basic] converts integers
  with `logging.getLevelName` before calling Rust.
- **Documentation.** The [users' guide][users] says that levels are per logger
  and never inherited, in its control-levels section, its standard-library
  differences, and its `log::log_enabled!` notes.

## Goals and non-goals

- Goals:
  - Separate configured and effective thresholds, with `NOTSET` meaning
    "inherit" (LI-1).
  - Fix the rules for omitted and explicit `NOTSET`, the root `WARN` default,
    and `with_default_level()` (LI-2).
  - Maintain effective thresholds under a stated lock and visibility contract
    (LI-3).
  - Give admission, both Rust bridges, and inspection one contract (LI-4).
  - Define the evidence and the fallback gate (LI-5).
- Non-goals:
  - Handler thresholds, which RFC 0004 specifies. Both RFCs share one parser and
    one encoding.
  - Reparenting, a process-wide mode, or changes to record dispatch.

## Proposed design

### Threshold model

The shared module `rust_extension/src/level/threshold.rs` separates a logger's
configuration from record severity:

```rust
/// A logger's own threshold. `NotSet` holds no severity: the logger inherits
/// the threshold of its nearest explicit ancestor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Threshold {
    /// No threshold of this logger's own.
    NotSet,
    /// An explicit minimum record severity.
    Level(FemtoLevel),
}

/// Set in an encoded slot when the slot carries no severity.
pub(crate) const NOT_SET_BIT: u8 = 0x80;

/// Python-free threshold state for one registered logger.
pub(crate) struct ThresholdSlots {
    /// `encode` of the configured threshold, as `level` reports it.
    configured: AtomicU8,
    /// `encode` of the threshold admission uses.
    effective: AtomicU8,
}

pub(crate) const fn encode(threshold: Threshold) -> u8 {
    match threshold {
        Threshold::NotSet => NOT_SET_BIT,
        Threshold::Level(level) => level as u8,
    }
}

pub(crate) const fn admission_floor(slot: u8) -> u8 {
    slot & !NOT_SET_BIT
}
```

`Threshold` does not derive `Default`, because a new non-root logger is
`NotSet` and the root logger is `Level(FemtoLevel::Warn)`, and a default would
hide that. `FemtoLevel` gains no `NotSet` variant, so no record can carry
`NOTSET` (LI-1).

Raw `0` already means `TRACE`, so a sentinel would need a branch or a `min` on
the admission path. The tag bit lets a `NotSet` effective slot floor to
`TRACE`, which admits every severity, using one `AND`. The index holds
`Arc<ThresholdSlots>` in place of `Arc<AtomicU8>`, and the logger holds the same
`Arc`. An effective slot carries `NOT_SET_BIT` only when no explicit threshold
exists on its chain.

### Python API

```python
class FemtoLogger:
    @property
    def level(self) -> str: ...  # configured: "NOTSET" or a canonical name
    def set_level(self, level: ThresholdArg) -> None: ...
    def getEffectiveLevel(self) -> str: ...  # see Outstanding decision 3
    def isEnabledFor(self, level: LevelArg) -> bool: ...  # record severities
```

`set_level` parses with `Threshold::parse_py`. `log` and `isEnabledFor` keep
the name-only rule for record severities.

| Input                                            | `set_level`, builders, configuration | `log`, `isEnabledFor` |
| ------------------------------------------------ | ------------------------------------ | --------------------- |
| `"NOTSET"` in any letter case                    | `NotSet`                             | `ValueError`          |
| `"TRACE"` to `"CRITICAL"`, `"WARN"`, `"WARNING"` | `Level(_)`                           | `Level(_)`            |
| `"20"` (digits inside a string)                  | `ValueError`                         | `ValueError`          |
| `0`                                              | `NotSet`                             | `TypeError`           |
| `5`, `10`, `20`, `30`, `40`, `50`                | `Level(_)` (`5` is `TRACE`)          | `TypeError`           |
| Any other integer, such as `15`                  | `ValueError`                         | `TypeError`           |
| `True` or `False`                                | `TypeError`                          | `TypeError`           |
| Any other type                                   | `TypeError`                          | `TypeError`           |

_Table 1: Accepted level arguments by call site._

An unknown string keeps the `invalid log level: {s}` message. A rejected
integer lists the accepted set. `level` and `getEffectiveLevel()` return
canonical strings, and no raw native number crosses the Python boundary, as ADR
0014 requires for handlers.

Keep `LevelName` and `LevelArg` restricted to record severities. Define
`ThresholdArg` as the union of `LevelArg` (which includes `FemtoLevel`),
`Literal["NOTSET"]` and the integer literals in Table 1. Use it for `set_level`,
`LoggerMutationBuilder.with_level` and the configuration builders. Declare
`getEffectiveLevel` with a suppression comment that states its reason; add the
missing builder entries; and change the `config_protocol.py` docstring from
"effective" to "configured".

### Configuration contracts

Each plan resolves to `Option<Threshold>`. `None` means the level was omitted,
and `Some(NotSet)` means an explicit `"NOTSET"`.

| Input                                  | New named logger | Existing named logger | Root                            |
| -------------------------------------- | ---------------- | --------------------- | ------------------------------- |
| Level omitted, no default              | `NotSet`         | Unchanged             | Unchanged (`WARN` when created) |
| Level omitted, `with_default_level(t)` | `NotSet`         | Unchanged             | `t`                             |
| Level `"NOTSET"`                       | `NotSet`         | `NotSet` (inherits)   | `NotSet`                        |
| Level `"WARN"` or another explicit     | `Level(_)`       | `Level(_)`            | `Level(_)`                      |

_Table 2: Level results by configuration input._

- `with_default_level()` applies only to the root entry, and only when that
  entry omits its level. Named loggers would otherwise be cut off from
  inheritance. This changes `build.rs` line 287.
- An omitted level leaves an existing logger's value in place, which matches
  `apply_logger_plan` today and CPython's `dictConfig`[^3]. Only an explicit
  `"NOTSET"` returns a named logger to inheritance.
- `dictConfig()` passes its `level` value to the parser, so integers become
  valid (Table 1). `fileConfig()` reads text, so `level = 20` in an INI file
  stays invalid and the names are the only accepted form. `dictConfig()` keeps
  its required root entry, and `fileConfig()` keeps
  `disable_existing_loggers=True`.
- `basicConfig()` sets root's level after attaching handlers, only when `level`
  is supplied. `_set_logger_level` stops converting integers, so Rust alone
  interprets them.
- Runtime mutations carry `Option<Threshold>`. Every logger is fetched before
  any threshold changes, so a refused fetch leaves thresholds unchanged.
  Loggers created before the refusal stay registered, as the registry documents.
- Parse errors occur while staging, before live state changes. The commit phase
  cannot fail after the capacity check, so a failed `build_and_init()` leaves
  every threshold unchanged.
- Level operations never change `disabled`.

### Registry, synchronization, and admission

#### Update algorithm

The registry gains a children index, maintained on insertion and cleared by
`reset_manager`. A `set_level` on a registered logger then runs:

1. Parse and encode the threshold with no lock held.
2. Take the `MANAGER` write lock. If the index entry for the name is not this
   logger's `Arc<ThresholdSlots>`, the logger is standalone: store
   `encode(threshold)` into both slots and stop.
3. Plan the changed logger's own effective slot first. An explicit threshold
   supplies its encoded value. For `NOTSET`, copy the parent's effective value
   or use `NOT_SET_BIT` for root. Include this slot even for a leaf.
4. Walk the children breadth-first from the changed logger, descending only into
   children whose configured slot is `NOT_SET_BIT`. Each visited logger's new
   effective value is its parent's planned value.
5. Under `MAX_LEVEL_UPDATE_LOCK`, widen the facade maximum before any store if
   a new floor is more permissive.
6. Store the changed logger's configured slot, then its own effective slot,
   then the descendants' effective slots in walk order, all with `Release`.
7. Recompute the facade maximum from the index, then release both locks.

```rust
/// Apply a configured threshold and re-derive inheriting descendants.
///
/// Holds the manager write lock for the walk. Nothing is dropped and no Python
/// callback runs under the lock.
pub(crate) fn apply_threshold(name: &str, slots: &ThresholdSlots, threshold: Threshold) {
    let mut manager = MANAGER.write();
    if !is_registered(&manager, name, slots) {
        slots.store_standalone(threshold);
        return;
    }
    commit_threshold_updates(plan_subtree_updates(&manager, name, threshold));
}
```

The lock order is `MANAGER`, then `MAX_LEVEL_UPDATE_LOCK`, then the index. It
already holds for configuration commits, and `update_logger_level` moves under
`MANAGER`. The walk is bounded by the named-logger cap. Under the manager write
lock, `commit_configuration` plans effective values from the staged
configuration in one breadth-first pass from root (O(N), N ≤ 10,000). Take
`MAX_LEVEL_UPDATE_LOCK` and widen the facade maximum to cover both the old and
planned values before the first store. Publish configured values and then
effective values with `Release`. Recompute the final maximum from the updated
index before releasing either lock.

#### Creation

Create root with both slots set to `Level(Warn)`. Create ancestors outermost
first. For a new non-root logger, use the requested threshold or default to
`NotSet`. An explicit severity initializes both slots to that severity. Only
`NotSet` copies the parent's effective value into the effective slot while
keeping the configured slot at `NotSet`. Initialize both slots under the
manager write lock before publishing the index entry. If the new threshold is
more permissive, widen the facade maximum under `MAX_LEVEL_UPDATE_LOCK` before
publication.

#### Visibility and memory ordering

Stores use `Release`. Admission and the `level` and `getEffectiveLevel()`
readers use `Acquire`, the same default as RFC 0004. The calling thread's later
admissions see the new thresholds once `set_level` returns. Another thread sees
them after an `Acquire` load that observes the store. No snapshot spans
loggers, so a producer may see an ancestor's new value beside a descendant's
old one. Each decision reads one logger's effective slot, so it always uses a
single threshold. The facade maximum is never narrowed before a looser
threshold is stored, so the prefilter cannot reject a record that its logger's
new threshold admits (LI-4).

#### Concurrency and detachment

Concurrent `set_level` calls, creations, and commits serialize on the `MANAGER`
write lock. `set_level` takes that lock in the same order as `get_logger`'s
write path, while holding the GIL, so it adds no GIL ordering. A new child
therefore always reads a parent value that a walk has settled.

`reset_manager` takes the `MANAGER` write lock, then `MAX_LEVEL_UPDATE_LOCK`.
With the bridge installed, it widens the facade maximum to `Trace` before the
first effective-slot store. It then copies each logger's configured value into
its effective slot and clears the index before releasing either lock. A
standalone logger's effective value equals its configured value, so a detached
logger behaves as standalone: `NotSet` admits `TRACE` and above and reports
`NOTSET`.

Parent lifetime follows the registry. A child names its parent and never holds
a reference to it, so no reference cycle exists. The registry never evicts a
logger, as ADR 0007 requires, so a parent outlives its children until
`reset_manager` detaches them all.

#### Admission and bridges

```rust
pub(crate) fn is_enabled_for(&self, level: FemtoLevel) -> bool {
    !self.is_disabled()
        && u8::from(level) >= admission_floor(self.slots.effective.load(Acquire))
}
```

`log_record_with_capture` calls the same helper in place of its raw load. For
the `log` bridge, a registered target reads its effective slot. An absent
target that cannot fit takes root's value. With root indexed, prediction for an
absent target that fits follows the creation default without calling Python.

- With default inheritance, walk dotted prefixes to the nearest indexed
  ancestor, falling back to root. Drop the `DEFAULT_LOGGER_LEVEL` facade floor.
- In the opt-in fallback, predict `INFO` regardless of ancestor thresholds.
  Include `INFO` in the facade fold alongside all indexed effective levels so
  the prefilter admits records for new loggers even under a `WARN` root.

Bridge installation indexes root. Reset preserves the `Trace` maximum from
before the first slot update through index removal. While root is absent, the
fold returns `Trace` even for an empty index, and the bridge admits valid
targets to normal logger resolution. The first lookup recreates and indexes
root before publishing a narrower maximum. The producer still applies the
resolved logger's effective threshold.

Parent propagation is unchanged. `dispatch_to_handlers` still bypasses ancestor
thresholds, so the producer gate is not re-entered at each ancestor.

#### Interaction with `disable_existing_loggers`

- Disabling is checked before any threshold, and level operations never change
  the `disabled` flag.
- Inheritance ignores `disabled` and `propagate`. A disabled ancestor still
  supplies its threshold to descendants.
- The disable sweep changes no thresholds, so re-enabling a logger restores
  admission under its current effective value.
- The keep set is unchanged. Configured names and their ancestors stay enabled.

## Requirements traceability

| Requirement                 | Satisfied by                                                                 |
| --------------------------- | ---------------------------------------------------------------------------- |
| LI-1 State and API          | `Threshold`, `ThresholdSlots`, `encode`, parser, stub aliases                |
| LI-2 Configuration          | Table 2 rules; `Option<Threshold>` in plans and mutations                    |
| LI-3 Timing and ownership   | Update algorithm under the manager write lock; creation and detachment rules |
| LI-4 Admission              | One-load `is_enabled_for`; prediction through the index; facade ordering     |
| LI-5 Evidence and migration | Oracle model test, witnesses, benchmarks B-A to B-D, comparison matrix       |

_Table 3: LI-1 to LI-5 and the design elements that satisfy them._

## Verification obligations

These are release gates for the implementation, not results claimed here.

- **Parser (LI-1):** cover every row of Table 1. Negative controls include
  `"NOTSET"` as a severity, `15`, `True`, and `"20"`.
- **Encoding (LI-1):** require `decode(encode(t)) == t` for every threshold
  `t`. Decode the tagged byte as `NotSet` and each encoded severity as its
  original `Level`. Separately check that `admission_floor(encode(t))` equals
  the raw severity for each explicit level and zero for `NotSet`. Both `NotSet`
  and explicit `TRACE` have floor zero but must decode distinctly.
- **Oracle model (LI-3, LI-4):** a property test generates random logger forests
  of depth six or less, with random `set_level`, creation, configuration and
  detachment operations. After each step it compares every effective slot with
  a recursive walk over the configured values. A copy-on-set implementation
  must fail the witnesses below.
- **Creation:** under a `WARN` parent, create a child explicitly at `DEBUG`
  and a sibling at `NOTSET`. Before any setter runs, check that the child
  reports `DEBUG` in both slots and admits `DEBUG`. The sibling must report
  configured `NOTSET`, inherit `WARN` and reject `DEBUG`.
- **Witnesses:** with root at `WARN`, set a named logger to `DEBUG`. Both
  that logger and its inheriting child must report and admit `DEBUG`. Reset the
  named logger to `NOTSET` and check that both report `WARN` and reject
  `DEBUG`. Repeat the change and reset on a leaf. An explicit intermediate
  stops inheritance. `set_level("NOTSET")` resumes it. A child created before a
  root change follows the root. An all-`NOTSET` chain reports `NOTSET` and
  admits `TRACE`. A standalone logger sharing a registered name is unaffected
  in both directions. A disabled child stays disabled. `propagate=False` leaves
  inherited admission unchanged.
- **Concurrency:** a stress test runs concurrent `set_level` and creation. After
  the threads join, the oracle must match, and each thread's own `set_level`
  must be visible to its next admission.
- **Concurrent reset:** install the bridge with only a `WARN` root and one
  inheriting child. Start with a `Warn` facade maximum. Pause reset just after
  the child's effective store, before index removal. On another thread, read
  the retained child's effective slot with `Acquire` and the facade maximum
  without taking the manager or index lock. Require `NOTSET` and `Trace`
  respectively, then resume reset. Delaying widening until index removal must
  fail this witness.
- **Configuration (LI-2):** a seeded configuration is replaced by one containing
  `15`. The original thresholds stay in force, shown by draining output through
  the original handlers. Scenarios cover omitted and explicit `NOTSET` in every
  configuration front end. With root and the facade at `WARN`, commit root at
  `DEBUG`. Pause after the root effective store and verify from a second thread
  that the facade already admits `DEBUG`. After commit, check the final maximum
  against the index.
- **Bridges:** `log` bridge tests for registered, absent-fitting,
  absent-not-fitting and invalid targets. A property test shows that the facade
  maximum bounds every indexed floor. Install the bridge, reset the manager and
  immediately emit a warning to an absent target without first looking up a
  logger. Verify facade admission and producer admission under the recreated
  root, then check the recomputed maximum against the new index.
- **Fallback bridge:** in opt-in mode, set root to `WARN` with no named
  loggers and spare registry capacity. Verify that the facade and bridge both
  admit `INFO` for an absent target. Emit the record and check that the newly
  created logger admits it at its explicit `INFO` threshold. With no capacity,
  verify that the bridge rejects it under root's `WARN`.
- **Cost (LI-5):** benchmarks follow the [section 11.1 regression
  gates][budgets] against the current baseline. Each B-A or B-B timing
  comparison fails only if the regression exceeds its class threshold **and**
  the `pyperf` t-test in section 5.4 finds it statistically significant.
  Measure each case separately at depths 1, 4 and 8.
  - B-A, admission: compare inherited and explicit thresholds against their
    respective baselines. Apply **Disabled hot path** (>3%) to rejected
    calls, **Enabled null** (>5%) to admitted calls with a null handler and
    **Caller latency, queued file/socket** (>5% p50 or >10% p99) to caller
    enqueue latency.
  - B-B, bridge: time `enabled()` for registered and absent targets, including
    the absent-target prefix walk. Apply **Disabled hot path** (>3%) to both
    true and false results because the measurement ends at the predicate,
    before record construction or dispatch.
  - B-C, `set_level`: fan-outs of 0, 100, 1,000 and 10,000 descendants, with
    concurrent `get_logger` latency measured during each walk.
  - B-D, configuration commit: one full recompute at 10,000 loggers.
- **Fallback trigger:** a failure of B-A or B-B against its gate, at any tested
  depth, invokes ADR 0016's opt-in fallback. It restores the `INFO` creation
  default for root, named and standalone loggers. Verify that unconfigured root
  and named loggers admit `INFO` and reject `DEBUG`. Inheritance requires
  explicit `NOTSET`, with the same encoding and meaning. Repeat B-A and B-B at
  every depth against the same baseline and gates in opt-in mode. If either
  still fails, block rollout, retain existing behaviour and return the failing
  path and measurements for design revision. The fallback avoids the prefix
  walk but retains the shared admission code. B-C and B-D are
  configuration-time costs. The benchmark design must set their budgets before
  implementation starts.
- **Comparison matrix (LI-5):** femtologging against pinned CPython 3.12.0 and
  picologging 0.9.3, covering ancestor threshold changes, resetting a child to
  `NOTSET`, explicit intermediates, all-`NOTSET` chains, standalone loggers,
  creation order, disabled parents and children, and `propagate=False`. The
  picologging observations in ADR 0016 are source readings, not executed
  evidence. Unsupported capabilities are reported, not emulated.

## Compatibility and migration

Each change in Table 4 is additive or intended. None alters an explicit
threshold. Required rows need a release note and a migration section.

| Area                            | Before                                             | After                                       | Obligation |
| ------------------------------- | -------------------------------------------------- | ------------------------------------------- | ---------- |
| New named logger, unconfigured  | `INFO`                                             | `NOTSET`, inherits root (`WARN` by default) | Required   |
| Root logger, unconfigured       | `INFO`                                             | `WARN`                                      | Required   |
| Standalone `FemtoLogger(name)`  | `INFO`                                             | `NOTSET`; admits `DEBUG` and `TRACE`        | Required   |
| `level` on an inheriting logger | `"INFO"`                                           | `"NOTSET"`                                  | Required   |
| `with_default_level(t)`         | Applies to every configured logger without a level | Applies to root only                        | Required   |
| `log` bridge, absent target     | `INFO`                                             | Inherited value, normally `WARN`            | Required   |
| Integer levels in setters       | `TypeError`                                        | Accepted under Table 1                      | Additive   |
| `getEffectiveLevel()`           | Absent                                             | Canonical string                            | Additive   |

_Table 4: Visible behaviour changes and their obligations._

Migration examples are illustrative until the feature ships:

```python
# Before: billing.invoices emitted INFO records with no configuration.
get_logger("billing.invoices").info("invoice sent")

# After: set the namespace's inherited threshold on root.
get_logger("root").set_level("INFO")
get_logger("billing.invoices").info("invoice sent")
```

Code that compares `getEffectiveLevel()` with an integer, such as
`getEffectiveLevel() == logging.DEBUG`, evaluates to `False` silently. The
guide must show `logger.getEffectiveLevel() == "DEBUG"` to preserve an exact
threshold comparison. Use `logger.isEnabledFor("DEBUG")` only to check
admission. An enabled logger at `TRACE` admits `DEBUG` without matching it. A
disabled logger at `DEBUG` matches the threshold but rejects the record.

The users' guide (control levels, standard-library differences, `log_enabled!`,
and `with_default_level()`), section 8 of the picologging guide, and the
release notes change with the implementation. Section 8 currently claims that
femtologging loggers do not inherit, which becomes false. The ADR must record
the decision before those documents change.

## Implementation dependencies

Tasks are described, not numbered. Numbers and issue links are assigned at
filing, against the current roadmap.

| Proposed task                      | Content                                                   | Depends on                  |
| ---------------------------------- | --------------------------------------------------------- | --------------------------- |
| Logger threshold slots             | Configured and effective slots, shared parser integration | Roadmap task 3.6.1          |
| Registry walk and children index   | Index, `apply_threshold`, commit recompute, detachment    | Logger threshold slots      |
| Admission and bridges              | Producer loads, bridge prediction, facade fold            | Registry walk               |
| Configuration and runtime mutation | Builders, `dictConfig`, `fileConfig`, `basicConfig`       | Logger slots, registry walk |
| Python API and stubs               | `getEffectiveLevel`, `level`, builder stubs               | Logger slots, registry walk |
| Evidence and benchmarks            | Oracle tests, B-A to B-D, comparison matrix               | Admission, configuration    |
| Documentation and migration        | Users' guide, section 8, release notes, examples          | Evidence, Python API        |

_Table 5: Proposed roadmap mapping, unnumbered until filing._

[Roadmap task 3.6.1](../roadmap.md) supplies the shared threshold type,
encoding and parser under RFC 0004. Logger slots reuse that work. Compatibility
evidence and migration documents wait for the threshold and registry contract,
as ADR 0016 requires.

## Alternatives considered

- **Compute on read.** Walking ancestors per admission is depth-linear and
  breaks the single-load requirement of ADR 0016.
- **Generation counter.** A global generation checked per record adds a load and
  a branch to every admission. Subtree writes are rarer, so it is rejected.
- **Sentinel value.** A reserved raw value needs a branch or `min` on admission.
  The tag bit achieves the same with one `AND`.
- **Copy a default into each logger.** Rejected by ADR 0016, which notes that it
  captures one moment and overwrites explicit choices.
- **Separate level mutex.** It would keep walks off the propagation read path,
  but creation would then need it too (Outstanding decision 4).
- **Opt-in inheritance.** Retained as ADR 0016's fallback, on the same encoding.

## Outstanding decisions

1. **Integer and string inputs (shared with RFC 0004).** Accept canonical
   names, case-insensitively and including `NOTSET`, plus the stdlib integers
   `0`, `5`, `10`, `20`, `30`, `40` and `50`, in setters, builders and
   configuration. Reject other integers with `ValueError` and `bool` with
   `TypeError`. Read-back returns canonical strings. Record-level calls keep
   names only, so `NOTSET` cannot enter a record by a second path. RFC 0004
   accepted this rule on 2026-12-14. Adopt the same rule here.
2. **Omitted level on an existing named logger.** Retain the configured value,
   as Table 2 states, which matches CPython and the current
   `apply_logger_plan`. This follows ADR 0016's distinction between new and
   existing named loggers.
3. **A numeric effective-level accessor.** An `effective_level_number()`
   method could return a stdlib-aligned integer. Recommendation: do not add it.
   Both `getEffectiveLevel()` and `level` return canonical strings. The
   migration guide must distinguish string equality from admission and warn
   that integer equality silently returns `False`. Revisit the accessor if
   migration evidence shows integer comparison in use.
4. **Update lock.** Option A walks under the `MANAGER` write lock, with the
   children index. Option B adds a dedicated level mutex ordered before
   `MANAGER`, which creation must also take. Recommendation: Option A, because
   creation already holds the write lock and walks are configuration-time work.
   Revisit if B-C shows walks delaying propagation reads beyond the gates.
5. **Facade floor.** Option A removes the `DEFAULT_LOGGER_LEVEL` floor,
   predicts absent targets from the nearest indexed ancestor, and ensures root
   is indexed at install. Option B keeps an `INFO` floor. Recommendation: use
   Option A for default inheritance once the facade property test passes. The
   opt-in fallback requires Option B and an `INFO` prediction for absent
   targets that fit, because those loggers start with an independent level.

## Recommendation

Accept LI-1 to LI-5 as designed: a configured and effective pair in the tag-bit
encoding, effective values maintained under the manager write lock, a root
default of `WARN`, and the parser rules in Table 1. Build logger slots on the
shared threshold type and parser from task 3.6.1, then add the registry walk.
If admission misses its budget, measure ADR 0016's opt-in fallback with `INFO`
defaults for all loggers, including root. Block rollout if it fails.

[^1]: [CPython 3.12.0 `Logger.getEffectiveLevel`](https://github.com/python/cpython/blob/v3.12.0/Lib/logging/__init__.py)
[^2]: [picologging 0.9.3 `logger.cxx`](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx)
[^3]: [CPython 3.12.0 `logging/config.py`](https://github.com/python/cpython/blob/v3.12.0/Lib/logging/config.py),
    `DictConfigurator` level handling. This is recorded from the CPython source
    as understood while drafting; recheck the pinned tag before implementation.

[adr0007]: ../adrs/adr-0007-bounded-logger-cardinality-and-shared-dispatch.md
[adr0011-builders]: ../adrs/adr-0011-builder-setter-const-contract.md
[adr0011-locks]: ../adrs/adr-0011-release-collection-locks-before-dropping-user-resources.md
[adr0014]: ../adrs/adr-0014-per-handler-level-thresholds.md
[adr0016]: ../adrs/adr-0016-level-inheritance.md
[budgets]: ../benchmarking-and-optimization-design.md#111-regression-gates
[pico-levels]: ../picologging-migration-guide.md#8-set-every-level-you-rely-on
[users]: ../users-guide.md
[level]: ../../rust_extension/src/level.rs
[logger-mod]: ../../rust_extension/src/logger/mod.rs
[worker]: ../../rust_extension/src/logger/worker.rs
[producer]: ../../rust_extension/src/logger/producer/mod.rs
[python-api]: ../../rust_extension/src/logger/python_api.rs
[max-level]: ../../rust_extension/src/log_compat/max_level.rs
[log-compat]: ../../rust_extension/src/log_compat/mod.rs
[tracing]: ../../rust_extension/src/tracing_compat/mod.rs
[registry]: ../../rust_extension/src/manager/registry/mod.rs
[capacity]: ../../rust_extension/src/manager/registry/capacity.rs
[build]: ../../rust_extension/src/config/build.rs
[config]: ../../rust_extension/src/manager/configuration.rs
[commit]: ../../rust_extension/src/config/runtime_mutation/commit.rs
[stub]: ../../femtologging/_femtologging_rs.pyi
[basic]: ../../femtologging/_basic_config.py
