# Architectural decision record (ADR) 0013: decline incremental dictConfig

## Status

Proposed. Recommend declining incremental `dictConfig` in favour of the
existing runtime configuration APIs. This assessment addresses
[issue #737][issue]; acceptance occurs through review and merge. It makes no
production change and proposes no implementation RFC or roadmap tasks.

## Date

2026-12-01.

## Context and problem statement

Applications sometimes need to change logging verbosity without rebuilding
handlers or restarting a service. A familiar dictionary spelling is useful when
a framework or deployment system already emits CPython configuration patches.
That interoperability need is distinct from the ability to change running
loggers programmatically.

Femtologging's [`_validate_dict_config`][validation] rejects the presence of
`incremental`, including `False`, with
`ValueError: incremental configuration is not supported`. Full configuration
uses `ConfigBuilder`. The [user guide][full-config] describes its guarantee as
no logger changes on failure, excluding filter-factory and import side effects.
This assessment preserves that boundary; it does not broaden the guarantee to
all external effects.

### Assessment against CPython logging

CPython supports `incremental: True`. Its [configuration reference][cpython]
limits updates to handler levels and logger levels and propagation; formatter
and filter definitions are ignored. It also ignores `disable_existing_loggers`
in incremental mode. Existing handlers are reused, not reconstructed. Root
logger level changes are supported; root propagation has no ancestor to affect.

This is a real compatibility gap for applications that already deliver stdlib
incremental dictionaries. It is not simply an alias for full configuration:
validation, ignored fields, handler identity and missing-handler diagnostics
need separate treatment. A logger-only subset would still fail applications
that patch handler levels. Femtologging already rejects handler `level` in
`dictConfig`, as recorded in the [migration guide][migration].

The operational need to adjust logger verbosity is already met by `set_level()`,
`set_propagate()` and `RuntimeConfigBuilder`. The supplied issue identifies no
consuming framework or deployment contract that requires the stdlib dictionary
spelling rather than these APIs. This is limited evidence for prioritization,
not proof that no application needs it. Exact dictionary interoperability
remains an acknowledged cost of declining the feature.

### Assessment against picologging 0.9.3

Picologging 0.9.3 rejects incremental configuration with
`ValueError: Incremental option is not supported.` The migration guide's
[paired example][migration] records that result, with its baseline pinned by
[`picologging_baseline_support.py`][baseline]. Femtologging therefore loses no
supported incremental behaviour when migrating from that version. Matching
CPython here would add a capability beyond the picologging baseline, rather
than repair picologging parity. This assessment makes no claim about later
picologging releases.

### Existing runtime alternative and its limits

The [runtime configuration guide][runtime-guide] describes
`LoggerMutationBuilder.with_level()` and `.with_propagate()`, batched through
`RuntimeConfigBuilder.with_logger()` or `.with_root_logger()` and `.apply()`.
For loggers whose attachments are recorded in the configuration registry,
scalar-only mutations can retain those registered handlers without declaring
replacement handler builders. Direct logger setters are appropriate for a
single logger, including one with manually attached handlers.

The builder is not a generic translator for stdlib patches. It uses registered
attachment metadata, supports explicit handler and filter graph changes, and
has no equivalent in-place handler-level patch operation. Append and remove
operations require metadata from prior `ConfigBuilder.build_and_init()`.
Applications must choose the supported mutation explicitly; changing a logger
threshold is not equivalent to changing one destination's threshold.

## Options considered

| Option                             | Benefit                                     | Cost or limitation                                                                        |
| ---------------------------------- | ------------------------------------------- | ----------------------------------------------------------------------------------------- |
| Implement CPython incremental mode | Accept existing stdlib patch dictionaries   | Separate validation and handler-level semantics, compatibility tests and failure contract |
| Accept only logger patches         | Reuse some runtime scalar operations        | Misleading partial compatibility; handler patches still fail                              |
| Decline and use runtime APIs       | Keep one explicit runtime mutation contract | Applications must translate their intent into supported APIs                              |

_Table 1: Alternatives assessed against configuration interoperability._

Even an adapter over `RuntimeConfigBuilder` would need to distinguish full
configuration from a patch before ordinary section validation and handler
construction. It would have to define omitted fields, ignored sections, unknown
identifiers, root handling and failures across multiple updates. Sharing the
Rust machinery would reduce duplication but would not remove this public
contract or its test burden.

## Decision outcome / proposed direction

In the context of runtime verbosity changes and configuration compatibility,
facing a CPython gap but no picologging 0.9.3 regression, the recommendation is
for the existing runtime APIs and against incremental `dictConfig`, to keep
validation and failure behaviour explicit, accepting the need to adapt stdlib
patch-producing integrations.

Decline implementation. Retain the current rejection, including rejection of
`incremental: False`; accepting that value alone is outside this assessment.
Use direct logger setters for individual scalar changes and the documented
runtime builder for coordinated changes to managed configurations. Use a full
configuration only when rebuilding the configuration is intended.

### Failure semantics

The existing [runtime apply implementation][runtime-apply] validates and plans
before publication. Validation failures do not publish the planned changes.
Later failures can leave construction side effects or newly registered loggers;
these are not rolled back. [Commit application][runtime-commit] resolves logger
updates before applying them, then updates individual loggers and the registry.
This does not establish a simultaneous snapshot across all loggers for
concurrent producers. Already queued records retain their original handlers, as
the runtime guide explains.

Declining the feature introduces no new atomicity promise. A future proposal
would have to specify whether it follows CPython's failure behaviour or offers
stronger validation-before-publication guarantees, and distinguish failed-call
rollback from visibility to concurrent producers and external side effects.
Calling the mode incremental would not settle any of those questions.

## Reconsideration criteria

Revisit this decision when a concrete integration needs unchanged CPython
incremental dictionaries and adaptation through runtime APIs is demonstrably
inadequate. The evidence should include representative payloads, whether
handler-level updates are required, and expected failure and concurrency
behaviour. That proposal must assess both baselines again. If implementation is
then chosen, an RFC and phase 3 roadmap steps and tasks must precede production
work, including tests for retained handler identity, ignored sections, unknown
IDs, invalid levels, root updates and failures mid-request.

## Consequences

- The CPython interoperability gap remains explicit; picologging 0.9.3 parity
  does not require this feature.
- Existing runtime APIs remain the supported route for live changes, within
  their documented metadata, handler and failure constraints.
- This task delivers the assessment ADR only, with discovery links. No RFC,
  phase 3 implementation tasks or production changes follow this recommendation.

[issue]: https://github.com/leynos/femtologging/issues/737
[cpython]: https://docs.python.org/3.13/library/logging.config.html#incremental-configuration
[validation]: ../../femtologging/config.py
[full-config]: ../users-guide.md#use-dictconfig
[migration]: ../picologging-migration-guide.md#5-translate-configuration
[baseline]: ../../tests/picologging_baseline_support.py
[runtime-guide]: ../users-guide.md#change-configuration-at-runtime
[runtime-apply]: ../../rust_extension/src/config/runtime_mutation/apply.rs
[runtime-commit]: ../../rust_extension/src/config/runtime_mutation/commit.rs
