# Architectural decision record (ADR) 0016: level inheritance and effective levels

## Status

Accepted — 2026-12-10, for [issue #729][issue]. This change makes no production
change and does not itself authorize implementation. [RFC 0006][rfc0006] is the
request for comments (RFC) that this acceptance authorizes; phase 3 roadmap
additions and implementation issues follow acceptance of that RFC. Merging this
ADR alone does not complete issue #729. Revised on 2026-12-10, before
acceptance that day, to adopt CPython's default inheritance and to align
`NOTSET` with handler thresholds in ADR 0014.

## Date

2026-12-01.

## Context and evidence

The implementation baseline is commit
`c2e5f6b8e4811cfe875a964a18b711d71571face`. The
[user guide](../users-guide.md#differences-from-the-standard-library)
deliberately specifies independent logger levels, each initially `INFO`. This
is a product choice to reconsider, not an accidental missing branch in level
parsing.

The baseline has these relevant contracts:

- `rust_extension/src/level.rs` represents record severities from `TRACE` to
  `CRITICAL`; `NOTSET` is not a severity. The raw zero value already means
  `TRACE`, so a new inheritance state cannot reuse it as a numeric sentinel.
- `rust_extension/src/logger/python_api.rs` exposes `set_level()` and a string
  `level` property, but no `getEffectiveLevel()`. Directly constructed loggers
  are unregistered and have no parent.
- `rust_extension/src/config/build.rs` builds a configured logger's threshold
  from its explicit level or `ConfigBuilder.with_default_level()`. This is a
  configuration-time assignment, not a live default for the registry. It can
  affect an existing logger explicitly named by the configuration, including
  the required root entry; an omitted existing named logger retains its level.
- `rust_extension/src/manager/registry/mod.rs` creates dotted ancestors and
  indexes shared atomic thresholds for Python-free Rust bridge checks.
  `rust_extension/src/config/runtime_mutation/commit.rs` applies runtime level
  changes through `set_level()`. Inheritance must reach both paths.
- `disable_existing_loggers` controls admission independently of thresholds.
  The existing policy protects configured names and their ancestors, disables
  other existing names, and clears their attachments. A level change must not
  silently re-enable a disabled logger.

The issue cites
[section 8 of the picologging migration guide](../picologging-migration-guide.md#8-set-every-level-you-rely-on),
which confirms the comparison: picologging inherits a logger's effective level
from its parent, while femtologging starts each logger at `INFO` and requires a
configuration to name an existing logger to change its level. The source paths
above ground the local configuration and registry details needed for the RFC.

[CPython 3.12.0][cpython] walks the logger and its parents until the first
non-zero level in `getEffectiveLevel()`. Its `isEnabledFor()` separately caches
admission decisions and checks disabled state. Its handler propagation does not
reapply ancestor logger thresholds. `propagate=False` stops handler
propagation, not level inheritance. If every threshold is `NOTSET`, the
resolved level is `NOTSET`; root normally starts at `WARNING`.

[Picologging 0.9.3][picologging] also exposes `getEffectiveLevel()`, but stores
`effective_level`. Parent assignment scans the ancestor chain; `setLevel()`
updates the cache and recursively updates children whose own level is `NOTSET`.
Source inspection also shows `setLevel(NOTSET)` copying zero into that cache
rather than resolving the parent again. Therefore, the shared concept does not
establish parity for every mutation sequence. These are source observations,
not results from an executed cross-library test suite. CPython supplies the
intended inheritance semantics; picologging supplies a comparison baseline
whose discrepancies must remain visible.

## Decision drivers

Applications need a discoverable way to configure a namespace once and have
participating children follow subsequent changes, including children created
later. Existing explicit thresholds must remain useful boundaries. The design
must preserve cheap rejection before capture and formatting, bounded registry
cardinality, and Rust enablement checks that do not attach to Python.

Femtologging is pre-1.0; this proposal does not claim a SemVer requirement for
compatibility wrappers. CPython behaviour is the default preference: diverge
only where measured cost or femtologging's native model requires it, and then
keep logger and handler thresholds consistent with each other (ADR 0014). No
parallel legacy implementation or temporary adapter is required.

## Proposed decision

In the context of Python logging adoption, facing independent per-logger
thresholds that surprise CPython and picologging users, this proposal selects
CPython's model, in which loggers inherit by default through `NOTSET`, with
effective-level inspection. It rejects an opt-in-only model and a process-wide
mode, achieves namespace configuration that reaches loggers created later, and
accepts a visible change to default output.

The scope is as follows:

1. Newly created non-root loggers start at `NOTSET`, so they inherit. Root
   starts at `WARNING`, as in CPython and picologging. `NOTSET` means that the
   logger sets no threshold of its own; it is a threshold state, never a record
   severity, and does not imply numeric-level parity with Python logging. ADR
   0014 gives a handler's `NOTSET` the same meaning. A handler has no parent,
   so its `NOTSET` admits everything that the logger gate passed.
2. Resolve a `NOTSET` logger through its actual parents to the first explicit
   threshold. Ignore `propagate` and disabled flags during this lookup. Root
   and a directly constructed parentless logger terminate the chain; if no
   explicit threshold exists, resolve to `NOTSET`, admitting all supported
   record severities subject to independent disabling and filters. Matching a
   registered name does not attach a standalone logger to it.
3. Expose configured and effective thresholds separately. Preserve `level` as
   the configured canonical string, including `NOTSET`; add
   `getEffectiveLevel()` returning a canonical string. Both differ from
   CPython's integer API exactly as handler thresholds do in ADR 0014. Whether
   to accept and return stdlib integer constants is one shared question for
   both RFCs.
4. Configuration follows CPython's `dictConfig()`. When a named entry omits
   `level`, a new logger starts at `NOTSET` and inherits. An existing logger
   keeps its configured threshold. Explicit `NOTSET` restores inheritance.
   `with_default_level()` sets the root entry's level when the configuration
   gives none; it no longer assigns explicit thresholds to named entries, which
   would cut them off from inheritance. Ancestors created only to complete
   registry topology start at `NOTSET` and are transparent to inheritance.
5. Runtime changes between explicit and inherited thresholds take effect for
   dependent descendants, including descendants created later. Explicit
   intermediate thresholds stop inheritance. Keep disabling, attachment
   management, and record propagation policy separate.
6. Require one effective-level contract for inspection, producer admission,
   and Rust bridge enablement. An accepted child record must not be rejected
   solely by an ancestor logger threshold during propagation. The existing
   `dispatch_to_handlers()` forwarding path already bypasses ancestor level
   admission; the RFC must preserve this separation rather than re-entering the
   producer level gate at each ancestor.
7. Maintain effective thresholds rather than walking ancestors on every call.
   `set_level()` updates the changed logger and its inheriting descendants,
   bounded by the registry cardinality limit in ADR 0007, and a new logger
   configured at `NOTSET` takes its parent's effective threshold at creation.
   Admission stays a single atomic load, as it is today. CPython caches
   admission decisions and picologging stores an effective level for the same
   reason. If the admission budgets in LI-5 cannot be met, the fallback is the
   opt-in model below, with the same `NOTSET` meaning, so that logger and
   handler thresholds stay consistent.

## Alternatives rejected

### Explicit opt-in, retaining independent `INFO` defaults

An earlier draft of this record selected this model: every logger starts at
`INFO` and inherits only after an explicit `NOTSET`. It changes no existing
output, but it leaves femtologging's default unlike both CPython and
picologging, so every migrating application must opt each namespace in.
Rejected as the default. It remains the fallback if maintained effective
thresholds fail the admission budgets, keeping `NOTSET`'s meaning unchanged.

### Process-wide opt-in mode

A global switch introduces mode-dependent construction and configuration,
especially when libraries create loggers before application initialization. The
per-logger threshold already expresses participation. Adding a second control
would multiply combinations without answering an additional need.

### No inheritance, documentation only

Clarifying the current model would reduce surprises but still require callers
to enumerate children whenever a namespace threshold changes. It would not
cover participating loggers created later. Better documentation is necessary
but insufficient for this use case.

### Copy a default into every current logger

Bulk assignment captures only one point in time and overwrites explicit choices
unless it tracks additional provenance. It does not express a live parent
relationship. `with_default_level()` must not quietly acquire this meaning.

## Requirements for the subsequent RFC

After ADR acceptance, the RFC must provide a concrete implementation contract
covering the following requirements. These are design obligations, not filed
roadmap tasks or a pre-approved execution plan.

- **LI-1 — State and API:** distinguish record severity, configured threshold,
  and effective threshold; define Rust types and Python signatures, parser
  errors, stubs, direct construction, and root behaviour. Reuse the existing
  logger, level parser boundaries, and manager rather than adding a second
  logger registry. Keep `NOTSET` invalid as an emitted record severity.
- **LI-2 — Configuration:** specify omitted versus explicit `NOTSET` values,
  the root `WARNING` default, and `with_default_level()` under default
  inheritance, across builders, `dictConfig()`, `fileConfig()`,
  `basicConfig()`, and `RuntimeConfigBuilder`. Preserve disable policy and
  describe failure and rollback behaviour using the existing staging and
  runtime mutation paths.
- **LI-3 — Timing and ownership:** confirm maintained effective thresholds,
  or justify computed-on-read, with a reasoned cost model. Specify
  synchronization, lock ordering, parent lifetime, and the visibility guarantee
  after a setter returns. Address concurrent registration, configuration, and
  level changes; avoid Python callbacks and resource destruction under registry
  locks.
- **LI-4 — Admission:** integrate the producer level gate, shared threshold
  index, conservative facade maximum, absent-target admission, and registry
  capacity fallback. State what concurrent readers may observe and how false
  rejection is prevented. Preserve disabled-logger rejection and counters.
- **LI-5 — Evidence and migration:** define a comparison matrix against pinned
  CPython and picologging releases. Include parent changes, resetting a child to
  `NOTSET`, explicit intermediates, all-`NOTSET` chains, standalone loggers,
  creation order, disabled parents and children, and `propagate=False`. Specify
  witnesses that distinguish inherited from copied thresholds and benchmarks
  that actually exercise inherited admission at multiple depths. Publish
  examples, migration guidance for the root `WARNING` default, and the
  string-return boundary without describing the result as a drop-in
  replacement. Gate default inheritance on the existing admission budgets;
  failure invokes the opt-in fallback.

The RFC outline is: conformance basis and baseline; threshold model and API;
configuration contracts; registry, synchronization, and admission; failure
semantics; verification and performance evidence; migration; and dependency
handoff. Its implementation mechanism remains deliberately undecided here.

## Delivery dependencies and acceptance

The maintainer is the decision authority. Acceptance must be recorded in this
ADR and merged before the RFC is treated as accepted implementation design. The
RFC author then resolves LI-1 through LI-5; its review must explicitly accept
the synchronization and configuration contracts.

Only after RFC acceptance may phase 3 gain implementation steps and filed
tasks. The required work breakdown must make the threshold/registry contract a
prerequisite for configuration and admission integration, and make both a
prerequisite for compatibility evidence and migration documentation. Task
numbers and dependency links are assigned then, against the current roadmap. No
speculative roadmap numbers or issue dependencies are created here.

Issue #729 remains incomplete until the ADR and RFC are merged and those tasks
are filed with dependencies. Documentation gates and automated review establish
document quality; neither constitutes architectural acceptance. Before the RFC
uses this baseline, refresh source references after any rebase or upstream
change, including rechecking section 8 of the migration guide.

## Consequences

- If the proposal is accepted and implemented, loggers inherit by default and
  root starts at `WARNING`, as in CPython. Applications that relied on every
  logger emitting `INFO` without configuration must set the root level; release
  notes and the migration guide must say so.
- The accepted ADR requires an RFC and then phase 3 implementation work,
  including configuration, bridge consistency, and migration evidence.
- This proposal changes no runtime behaviour and makes no performance claim;
  implementation, validation, and release remain separate deliverables.

[issue]: https://github.com/leynos/femtologging/issues/729
[rfc0006]: ../rfcs/rfc-0006-level-inheritance-and-effective-levels.md
[cpython]: https://github.com/python/cpython/blob/v3.12.0/Lib/logging/__init__.py
[picologging]: https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx
