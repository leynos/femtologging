# Architectural decision record (ADR) 0013: retain the closed log level set

## Status

Proposed. Recommend declining custom log levels for [issue #735][issue].
Maintainer acceptance is pending; this assessment introduces no production
change and proposes no implementation RFC or roadmap tasks.

## Date

2026-12-01.

## Context and problem statement

The question is whether applications need to register arbitrary numeric
severities and names, rather than use Femtologging's fixed levels. CPython
`logging` and picologging provide different compatibility baselines. Supporting
one does not establish a requirement to reproduce every feature of the other.

### Assessment against both baselines

CPython `logging` supports integer severities and `addLevelName()`, which
registers a number-to-name association. An application can register `NOTICE` at
25 and emit it with `logger.log(25, "service ready")`; registration does not
itself create a `logger.notice()` method. With an enabled logger and no other
rejection, a minimum threshold of `INFO` (20) admits that record and `WARNING`
(30) excludes it.[^1] This is a real compatibility gap for applications whose
routing or output contract depends on an intermediate severity.

CPython's logging HOWTO nevertheless advises caution with custom levels,
especially in libraries, because independent definitions can conflict.[^2]
Availability demonstrates precedent, not evidence that Femtologging adopters
require it.

Picologging 0.9.3 is the baseline specified by the issue. Its upstream
limitations page explicitly excludes custom logging levels.[^3] Retaining a
closed set therefore leaves no custom-level parity gap against that baseline.
This exclusion does not prove that picologging users never wanted the feature,
nor that Femtologging should reject all features absent from picologging.

Issue #735 supplies `NOTICE` at 25 as an example and reports no adopter need so
far. It identifies no concrete consuming application, required numeric output,
or acceptance scenario that cannot tolerate existing severities. This is a
bounded assessment of the issue and the inspected repository, not a survey of
all users or proof of absent demand. On the available evidence, CPython
precedent alone does not justify changing the level model.

### Existing implementation and cost

The following source contracts were inspected for this assessment:

- [`FemtoLevel`][levels] is an ordered `repr(u8)` enum. `TRACE`, `DEBUG`,
  `INFO`, `WARN`, `ERROR`, and `CRITICAL` map to 0 through 5; `WARNING` is an
  input alias for `WARN`. Numeric conversion accepts only those six values.
  Python extraction parses a string; there is no registration API.
- [Logger admission][producer] compares the numeric enum value with an atomic
  byte threshold. [Configuration builders][config] store `FemtoLevel` values.
  Arbitrary CPython integers cannot simply be passed through these contracts.
- [`LevelFilter`][filter] applies a maximum severity (`record <= max_level`),
  whereas logger admission uses a minimum. Both depend on the enum ordering; a
  new model must preserve their distinct directions.
- [Percent layouts][percent] render `levelno` from the enum's byte value and
  `levelname` from its canonical name. [Python formatter records][formatter]
  also expose the byte value. `INFO` therefore renders as 2, not CPython's 20.

The [picologging migration guide, section 10][migration], merged in PR #718
during this assessment, independently records both the custom-level exclusion
and the different `levelno` scale. The source links above establish the
implementation contracts; the guide citation is pinned to its inspected commit.

Implementing arbitrary severities would require a representation and ordering
contract beyond the closed enum. Named registration would also require rules
for name and number collisions, registry lifetime and concurrency, and when
queued records capture their names. Configuration, formatters, adapters, and
native logging bridges would need compatible mappings. Renumbering existing
levels would change observable output; retaining their numbers would need an
explicit policy for reconciling CPython's scale. No performance regression is
asserted without measurement, but these semantics and their validation would
span several changes rather than one parser extension.

## Options considered

### Keep the closed set

Retain current levels and decline arbitrary numeric levels and registration.
This preserves existing ordering and output, at the cost of excluding
applications that require exact custom severities. Selected on present need.

### Add a fixed `NOTICE` level or name aliases

A fixed addition could serve one demonstrated use case with less machinery, but
inserting it into the current numbering would still need a compatibility
decision. Aliasing `NOTICE` to `INFO` would lose independent threshold and
numeric semantics. Neither provides CPython custom-level compatibility, and
neither is justified by the example alone. Not selected.

### Implement arbitrary levels and a name registry

This could support applications with exact CPython severity contracts. It would
require a broader public model, migration policy, and evidence for the cost on
logging paths. Without a concrete consumer requirement, that commitment is
premature. Not selected.

## Proposed direction

In the context of Python logging compatibility, facing CPython's extensible
severity model and an unestablished adopter need, this proposal selects the
closed level set and rejects both a runtime registry and a speculative fixed
`NOTICE` addition, to preserve existing ordering and numeric output, accepting
that applications requiring custom levels cannot migrate without adaptation.

Recommend **not implementing custom log levels**. No RFC or phase 3 roadmap
step or task follows this decision, as permitted by issue #735. Maintainer
acceptance and merge of this ADR complete the assessment; publication as a
draft does not itself satisfy the issue's merged-ADR acceptance condition.

Applications can retain CPython logging where exact custom severity behaviour
is required. Where the application explicitly accepts losing the distinction,
it can map a custom category to an existing severity and retain the category in
its message or supported structured context. Such a mapping is lossy and must
not be described as numeric or threshold parity.

## Reconsideration criteria

Reopen the decision when a consuming application supplies an actual custom
level scheme, required threshold or receiver behaviour, and an explanation of
why existing levels with contextual data are inadequate. A successor assessment
must distinguish CPython compatibility from the picologging baseline and
establish the benefit before selecting a design. If implementation is then
chosen, require an RFC and phase 3 roadmap steps and tasks covering numbering,
registration, configuration, formatting, bridges, migration, and validation.

## Consequences

- Femtologging retains its current levels, numbering, and public APIs.
- Exact CPython custom-level compatibility remains intentionally unsupported;
  picologging's exclusion is precedent rather than proof of absent need.
- No production change, dependency, RFC, or implementation task is introduced.

[migration]: https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/docs/picologging-migration-guide.md#10-rebuild-record-dependent-code
[issue]: https://github.com/leynos/femtologging/issues/735
[levels]: ../../rust_extension/src/level.rs
[producer]: ../../rust_extension/src/logger/producer/mod.rs
[config]: ../../rust_extension/src/config/types/mod.rs
[filter]: ../../rust_extension/src/filters/level_filter.rs
[percent]: ../../rust_extension/src/formatter/percent.rs
[formatter]: ../../rust_extension/src/formatter/python.rs

[^1]: Python 3.12
      [`logging` reference](https://docs.python.org/3.12/library/logging.html#logging.addLevelName),
    including `Logger.log()` and level thresholds. Accessed 2026-12-01.

[^2]: Python 3.12
      [custom-level guidance](https://docs.python.org/3.12/howto/logging.html#custom-levels).
    Accessed 2026-12-01.

[^3]: Picologging
      [limitations](https://microsoft.github.io/picologging/limitations.html#logger).
    Accessed 2026-12-01; the page is unversioned, so the baseline version comes
    from issue #735 rather than a release-version label on that page.
