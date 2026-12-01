# Documentation Contents

This directory holds design notes for `femtologging` and references to relevant
libraries. Use the links below to explore each topic.

## Start here

- [users-guide.md](./users-guide.md)
  - Teaches femtologging from a first log message to production
    configuration and Rust integration.
- [CHANGELOG.md](../CHANGELOG.md)
  - Lists the consumer-facing changes in each release.
- [v0-2-0-migration-guide.md](./v0-2-0-migration-guide.md)
  - Upgrades an application from femtologging 0.1 to 0.2.0, breaking changes
    first.

## Setup and Workflow

- [dev-workflow.md](./dev-workflow.md)
  - Describes Makefile commands for building, linting, formatting and tests.
- [developers-guide.md](./developers-guide.md)
  - Records developer toolchain ownership and validation boundaries.
- [repository-layout.md](./repository-layout.md)
  - Maps the important paths to their responsibilities and says where new
    filters, sections, shape checks, and trust-boundary rules belong.
- [benchmarks/README.md](../benchmarks/README.md)
  - Documents the `femtobench` benchmark harness: the smoke command, its
    separate locked environment and competitor groups, and the results tree.
- [dependency-analysis.md](./dependency-analysis.md)
  - Summarizes third-party crates chosen for the Rust implementation.
- [documentation-style-guide.md](./documentation-style-guide.md)
  - Provides conventions for documentation and Python docstrings.
- [roadmap.md](./roadmap.md)
  - Lists milestones for porting picologging to a Rust/PyO3 implementation.
- [benchmarking-and-optimization-design.md](./benchmarking-and-optimization-design.md)
  - Designs the comparison suite: leaderboards, adapters, measurement
    protocols, result schema, and the `benchmarks/femtobench` layout.

## Migration guides

- [picologging-migration-guide.md](./picologging-migration-guide.md)
  - Moves an existing picologging 0.9.3 application to femtologging 0.2.0-beta1,
    naming where familiar calls behave differently and what each change asks
    of the application.
- [v0-1-0-migration-guide.md](./v0-1-0-migration-guide.md)
  - Records the v0.1.0 renames from British to Oxford spelling across the
    Rust modules and the Python surface.
- [v0-2-0-migration-guide.md](./v0-2-0-migration-guide.md)
  - Sorts every 0.2.0 change by what it asks of an existing application, with
    the exact errors and their fixes.

## Message formatting design

- [message-interpolation-and-layout-design.md][message-design]
  - Specifies message arguments, ownership, failure containment,
    independent record layouts, and implementation acceptance criteria.

## Requests for comments

- [rfcs/rfc-0001-host-owned-logging-shutdown.md](./rfcs/rfc-0001-host-owned-logging-shutdown.md)
  - Proposes explicit cleanup authority, ordering, idempotency, and delivery
    limits, with phase 3 follow-ups gated on acceptance.
- [rfcs/rfc-0002-explicit-brace-record-layouts.md](./rfcs/rfc-0002-explicit-brace-record-layouts.md)
  - Specifies the explicit brace record-layout grammar, typed build errors,
    configuration contracts, and verification for issue #730.
- [rfcs/rfc-0003-ini-formatter-and-filter-configuration.md](./rfcs/rfc-0003-ini-formatter-and-filter-configuration.md)
  - Specifies INI formatter declarations, explicit filter rejection,
    source-labelled diagnostics, and migration to `dictConfig()` for issue
    #731.
- [rfcs/rfc-0004-per-handler-level-thresholds.md](./rfcs/rfc-0004-per-handler-level-thresholds.md)
  - Specifies first-class handler thresholds, runtime `set_level()`, the
    producer check before handler filters, and verification for issue #727.
- [rfcs/rfc-0005-python-call-site-fields.md](./rfcs/rfc-0005-python-call-site-fields.md)
  - Specifies bounded, opt-in Python call-site capture, `stacklevel` and
    truncation rules, and the performance envelope for issue #728.
- [rfcs/rfc-0006-level-inheritance-and-effective-levels.md](./rfcs/rfc-0006-level-inheritance-and-effective-levels.md)
  - Specifies default `NOTSET` inheritance, maintained effective thresholds,
    configuration behaviour, and migration for issue #729.
- [rfcs/rfc-0007-configurable-third-party-handlers.md](./rfcs/rfc-0007-configurable-third-party-handlers.md)
  - Specifies the `allow_handler_classes` policy, class-path resolution,
    preflight, resource limits, and staged publication for issue #732.
- [rfcs/rfc-0008-picologging-handler-adapter.md](./rfcs/rfc-0008-picologging-handler-adapter.md)
  - Specifies the optional picologging handler adapter, its field matrix,
    exclusive ownership, and boundary tests for issue #733.

## Architecture decision records

- [adrs/adr-0013-decline-dollar-layouts.md](./adrs/adr-0013-decline-dollar-layouts.md)
  - Assesses dollar layouts against CPython and picologging, recommending
    declining implementation alongside the existing brace layout proposal.

- [adrs/adr-0012-message-interpolation-and-layout-styles.md][adr0012]
  - Records caller-side interpolation after level admission and independent
    brace record layouts, with explicit compatibility boundaries.

- [adrs/adr-0001-python-exception-logging.md](./adrs/adr-0001-python-exception-logging.md)
  - Proposes support for `exc_info` and `stack_info` in the Python logging API.
- [adrs/adr-0002-journald-and-otel-support.md](./adrs/adr-0002-journald-and-otel-support.md)
  - Records the phased design for Journald support and OpenTelemetry
    integration via `tracing`.
- [adrs/adr-0003-python-stdlib-filter-parity.md](./adrs/adr-0003-python-stdlib-filter-parity.md)
  - Records the decision to add phased parity for Python stdlib callback
    filters.
- [adrs/adr-0004-batching-optimizations-in-consumer-threads.md](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md)
  - Proposes drain-loop batching and vectored I/O optimizations for handler
    consumer threads.
- [adrs/adr-0005-four-tier-python-lint-architecture.md](./adrs/adr-0005-four-tier-python-lint-architecture.md)
  - Records the Python lint pipeline: Ruff, interrogate, PyPy-backed Pylint,
    df12-python-lints/ambrleaks, and the strict Skylos dead-code gate.
- [adrs/adr-0006-environment-seam-taxonomy.md](./adrs/adr-0006-environment-seam-taxonomy.md)
  - Records the ban on ambient process-environment access in the Rust
    extension and the injection shapes that replace it.
- [adrs/adr-0007-bounded-logger-cardinality-and-shared-dispatch.md](./adrs/adr-0007-bounded-logger-cardinality-and-shared-dispatch.md)
  - Records the bounds on logger names and registry size, and the shared
    dispatch pool that replaced one worker thread per logger.
- [adrs/adr-0008-release-pipeline.md](./adrs/adr-0008-release-pipeline.md)
  - Records the attested release pipeline, production feature set and
    idempotent PyPI/GitHub Release reconciliation.
- [adrs/adr-0009-main-branch-coverage-publication.md](./adrs/adr-0009-main-branch-coverage-publication.md)
  - Records the split between pull-request measurement and main-branch
    publication of the coverage baseline and CodeScene report.
- [adrs/adr-0010-spelling-config-builder.md](./adrs/adr-0010-spelling-config-builder.md)
  - Records adoption of the release-pinned spelling configuration builder, the
    live shared dictionary and the Python 3.14 interpreter pin.
- [adrs/adr-0011-builder-setter-const-contract.md](./adrs/adr-0011-builder-setter-const-contract.md)
  - Records the builders' `const` and `#[must_use]` setter contract, its
    compile-time fixtures and the disclosed `missing_const_for_fn` deferral.

- [adrs/adr-0011-release-collection-locks-before-dropping-user-resources.md](./adrs/adr-0011-release-collection-locks-before-dropping-user-resources.md)
  - Records the rule that logger and manager locks cover collection mutation
    only, so re-entrant destructors and finalizers run with no guard held.
- [adrs/adr-0013-level-filter-severity-bounds.md](./adrs/adr-0013-level-filter-severity-bounds.md)
  - Records the optional minimum bound on `LevelFilterBuilder`, forming an
    inclusive severity band with the existing maximum bound.
- [adrs/adr-0014-per-handler-level-thresholds.md](./adrs/adr-0014-per-handler-level-thresholds.md)
  - Proposes independent producer-side thresholds, configuration scope, and
    the acceptance sequence for issue #727.
- [adrs/adr-0015-python-call-site-fields.md](./adrs/adr-0015-python-call-site-fields.md)
  - Proposes bounded per-logger source capture, the raw-argument boundary, and
    the approval sequence for an implementation RFC and phase 3 roadmap work.
- [adrs/adr-0016-level-inheritance.md](./adrs/adr-0016-level-inheritance.md)
  - Proposes default level inheritance and defines the acceptance sequence
    for the RFC and phase 3 implementation tasks.
- [adrs/adr-0017-explicit-brace-formatter-layouts.md](./adrs/adr-0017-explicit-brace-formatter-layouts.md)
  - Assesses explicit brace layouts against CPython and picologging and
    records the acceptance sequence for the layout RFC and phase 3 roadmap
    work.
- [adrs/adr-0018-fileconfig-filters-and-formatters.md](./adrs/adr-0018-fileconfig-filters-and-formatters.md)
  - Assesses INI formatter parity and whether filters belong in fileConfig.
- [adrs/adr-0019-configurable-third-party-handlers.md](./adrs/adr-0019-configurable-third-party-handlers.md)
  - Proposes explicit authorization for third-party handler classes, the
    existing Python protocol, and bounded configuration ownership.
- [adrs/adr-0020-foreign-handler-compatibility.md](./adrs/adr-0020-foreign-handler-compatibility.md)
  - Proposes an explicit picologging handler adapter, with caller-capture and
    asynchronous execution requirements gated on ADR and RFC acceptance.
- [adrs/adr-0021-retain-closed-log-levels.md](./adrs/adr-0021-retain-closed-log-levels.md)
  - Assesses custom levels against CPython and picologging, recommending
    retention of the closed level set until a concrete need is established.
- [adrs/adr-0022-decline-logrecord-factories.md](./adrs/adr-0022-decline-logrecord-factories.md)
  - Assesses both logging baselines and recommends existing enrichment seams
    instead of a new record factory.
- [adrs/adr-0023-decline-incremental-dictconfig.md](./adrs/adr-0023-decline-incremental-dictconfig.md)
  - Assesses CPython and picologging baselines and recommends existing runtime
    APIs instead of incremental dictionary configuration.

## Logging Architecture

- [logging-class-overview.md](./logging-class-overview.md)
  - Presents a Mermaid class diagram showing CPython logging's hierarchy.
- <!-- markdownlint-disable-next-line MD013 -->
- [logging-cpython-picologging-comparison.md](./logging-cpython-picologging-
  comparison.md)
  - Compares CPython logging and picologging implementations and performance
    trade-offs.
- [logging-sequence-diagrams.md](./logging-sequence-diagrams.md)
  - Contains sequence diagrams illustrating logging call flows.

## Rust Port Design Notes

- <!-- markdownlint-disable-next-line MD013 -->
- [concurrency-models-in-high-performance-logging.md](./concurrency-models-in-
  high-performance-logging.md)
  - Examines picologging's hybrid lock strategy and contrasts it with Rust's
    compile-time safety and asynchronous patterns.
- [core_features.md](./core_features.md)
  - Summarizes picologging's key features prioritized for the Rust port.
- [formatters-and-handlers-rust-port.md](./formatters-and-handlers-rust-port.md)
  - Design for moving formatter and handler logic to Rust with thread safety.
- <!-- markdownlint-disable-next-line MD013 -->
- [logger-hierarchy-and-multi-handler.md](./logger-hierarchy-and-multi-
  handler.md)
  - Describes how loggers share handlers and inherit configuration via dotted
    names.
- [rust-extension.md](./rust-extension.md)
  - Describes the small PyO3-based Rust extension shipped in the project.
- [add-python-bindings.md](./add-python-bindings.md)
  - Explains the `add_python_bindings` entry point and its feature gating.
- <!-- markdownlint-disable-next-line MD013 -->
- [cpython-abi-management-in-rust-with-pyo3.md](./cpython-abi-management-in-
  rust-with-pyo3.md)
  - Comprehensive guide to managing CPython ABI compatibility with PyO3.
- <!-- markdownlint-disable-next-line MD013 -->
- [rust-multithreaded-logging-framework-for-python-design.md](./rust-
  multithreaded-logging-framework-for-python-design.md)
  - Proposes a multithreaded Rust logging framework with strong compile-time
    safety.
- [rust-testing-with-rstest-fixtures.md](./rust-testing-with-rstest-fixtures.md)
  - Explains how to use the `rstest` crate for fixture-based tests.

[message-design]: ./message-interpolation-and-layout-design.md
[adr0012]: ./adrs/adr-0012-message-interpolation-and-layout-styles.md

## Benchmark planning

- [Femtobench skeleton execution plan][femtobench-plan]
  - Specifies the approval-gated package, competitor lock, and stub smoke
    workflow for roadmap item 6.1.1.

[femtobench-plan]: ./execplans/6-1-1-establish-benchmarks-femtobench-package-skeleton.md
