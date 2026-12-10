# Architectural decision record (ADR) 0016: opt-in level inheritance

## Status

Proposed for [issue #729][issue]. Maintainer acceptance is pending. This change
makes no production change and does not authorize implementation. The request
for comments (RFC) follows acceptance of this ADR; phase 3 roadmap additions
and implementation issues follow acceptance of that RFC. Merging this proposal
without recording acceptance does not satisfy those prerequisites.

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
compatibility wrappers. Retaining `INFO` is a deliberate default-behaviour
choice. No parallel legacy implementation or temporary adapter is required.

## Proposed decision

In the context of Python logging adoption, facing surprising independent
thresholds and existing explicit-level users, this proposal selects explicit
per-logger `NOTSET` inheritance with effective-level inspection, rejects both
implicit default inheritance and a process-wide compatibility mode, achieves
namespace configuration without changing untouched loggers, and accepts that
applications must opt participating loggers into inheritance.

The scope is as follows:

1. Keep newly created loggers, including root, at `INFO`. An explicit
   `NOTSET` threshold opts a logger into inheritance. This is a threshold
   state, never a record severity, and does not imply numeric-level parity with
   Python logging.
2. Resolve a participating logger through its actual parents to the first
   explicit threshold. Ignore `propagate` and disabled flags during this
   lookup. Root and a directly constructed parentless logger terminate the
   chain; if no explicit threshold exists, resolve to `NOTSET`, admitting all
   supported record severities subject to independent disabling and filters.
   Matching a registered name does not attach a standalone logger to it.
3. Expose configured and effective thresholds separately. Preserve `level`
   as the configured string, including `NOTSET`; add `getEffectiveLevel()`
   returning a canonical string. State the return-type difference from
   CPython's integer API. No new numeric severity API is part of this decision.
4. Keep `with_default_level()` a configuration-time assignment to the root
   entry and named entries lacking an explicit level. An explicit `NOTSET`
   entry overrides that default. A configured entry with neither a level nor a
   builder default preserves its existing threshold, or starts at `INFO` if
   newly created. Existing omitted loggers are not retroactively opted in.
   Ancestors created only to complete registry topology keep the normal
   creation default.
5. Runtime changes between explicit and inherited thresholds must take effect
   for dependent descendants, including later-created descendants explicitly
   set to `NOTSET`. Explicit intermediate thresholds stop inheritance. Keep
   disabling, attachment management, and record propagation policy separate.
6. Require one effective-level contract for inspection, producer admission,
   and Rust bridge enablement. An accepted child record must not be rejected
   solely by an ancestor logger threshold during propagation. The existing
   `dispatch_to_handlers()` forwarding path already bypasses ancestor level
   admission; the RFC must preserve this separation rather than re-entering the
   producer level gate at each ancestor.

## Alternatives rejected

### Inheritance by default

Starting all named loggers at `NOTSET` would make root configuration reach
otherwise untouched loggers. It would also reverse the documented `INFO`
behaviour and let parent changes alter existing admission assumptions. That
trade-off is unnecessary for the narrower need: explicit inheritance provides a
useful migration route. Changing the default would require a subsequent
explicit decision and release communication.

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
- **LI-2 — Configuration:** specify omitted versus explicit `NOTSET` values
  across builders, `dictConfig()`, `fileConfig()`, `basicConfig()`, and
  `RuntimeConfigBuilder`. Preserve disable policy and describe failure and
  rollback behaviour using the existing staging and runtime mutation paths.
- **LI-3 — Timing and ownership:** choose computed-on-read or maintained
  effective thresholds with a reasoned cost model. Specify synchronization,
  lock ordering, parent lifetime, and the visibility guarantee after a setter
  returns. Address concurrent registration, configuration, and level changes;
  avoid Python callbacks and resource destruction under registry locks.
- **LI-4 — Admission:** integrate the producer level gate, shared threshold
  index, conservative facade maximum, absent-target admission, and registry
  capacity fallback. State what concurrent readers may observe and how false
  rejection is prevented. Preserve disabled-logger rejection and counters.
- **LI-5 — Evidence and migration:** define a comparison matrix against pinned
  CPython and picologging releases. Include parent changes, resetting a child to
  `NOTSET`, explicit intermediates, all-`NOTSET` chains, standalone loggers,
  creation order, disabled parents and children, and `propagate=False`. Specify
  witnesses that distinguish inherited from copied thresholds and benchmarks
  that actually exercise inherited admission at multiple depths. Publish opt-in
  examples and the string-return boundary without describing the result as a
  drop-in replacement.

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

- Applications gain an explicit inheritance path if the proposal is accepted
  and implemented; untouched loggers retain independent `INFO` thresholds.
- The accepted ADR requires an RFC and then phase 3 implementation work,
  including configuration, bridge consistency, and migration evidence.
- This proposal changes no runtime behaviour and makes no performance claim;
  implementation, validation, and release remain separate deliverables.

[issue]: https://github.com/leynos/femtologging/issues/729
[cpython]: https://github.com/python/cpython/blob/v3.12.0/Lib/logging/__init__.py
[picologging]: https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx
