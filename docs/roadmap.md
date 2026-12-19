# Roadmap: Port picologging to Rust/PyO3

This roadmap consolidates the previous implementation and configuration
roadmaps into one execution plan. Tasks are grouped by strategic phase,
workstream, and measurable execution units, with citations to design sources
where applicable.

## 1. Foundation and core runtime

### 1.1. Baseline architecture and packaging

- [x] 1.1.1. Review picologging codebase and isolate core logging features. See
  [design §1](./rust-multithreaded-logging-framework-for-python-design.md#1-introduction).
- [x] 1.1.2. Evaluate dependencies and identify Rust equivalents. See
  [dependency analysis](./dependency-analysis.md) and
  [design §5](./rust-multithreaded-logging-framework-for-python-design.md#5-optimizing-for-performance).
- [x] 1.1.3. Design Rust crate layout and expose PyO3 bindings. See
  [design §3.1](./rust-multithreaded-logging-framework-for-python-design.md#31-key-components)
  and [rust extension](./rust-extension.md).
- [x] 1.1.4. Implement a basic logger in Rust with a matching Python API. See
  [design §3.1](./rust-multithreaded-logging-framework-for-python-design.md#31-key-components)
  and
  [design §6.1](./rust-multithreaded-logging-framework-for-python-design.md#61-balancing-api-familiarity-with-rust-idioms).
- [x] 1.1.5. Integrate the Rust extension into the Python packaging workflow.
  See [dev workflow](./dev-workflow.md#commands).

### 1.2. Logger model and thread-safe dispatch

- [ ] 1.2.1. Finalize `FemtoLogRecord` and core `FemtoLogger` behaviour. See
  [design §3.3](./rust-multithreaded-logging-framework-for-python-design.md#33-femtologrecord-structure)
  and
  [design §4.3](./rust-multithreaded-logging-framework-for-python-design.md#43-macros-for-ergonomic-and-safe-logging).
  - [x] Expand `FemtoLogRecord` with timestamp, source location, thread info,
    and structured key-values.
  - [x] Add `FemtoLevel` enum and per-logger level checks.
  - [x] Provide `debug!`, `info!`, `warn!`, and `error!` macros that capture
    source location.
  - [x] Route records to all configured handlers.
  - [x] Support attaching multiple handlers to a single logger.
  - [x] Allow one handler instance to be shared by multiple loggers safely.
- [x] 1.2.2. Build a `Manager` registry so `get_logger(name)` reuses existing
  loggers and establishes dotted-name parent relationships. See
  [design §3.1](./rust-multithreaded-logging-framework-for-python-design.md#31-key-components)
  and
  [configuration design §6](./configuration-design.md#6-logger-propagation).
- [x] 1.2.3. Implement `propagate` behaviour from child loggers to the root
  logger. See
  [configuration design §6.1](./configuration-design.md#61-propagation-semantics).
- [x] 1.2.4. Select and integrate a multi-producer, single-consumer (MPSC)
  channel for producer-consumer queues. See
  [design §5.3](./rust-multithreaded-logging-framework-for-python-design.md#53-impact-of-mpsc-channel-choice-on-throughput-and-latency).
- [x] 1.2.5. Ensure all threaded components satisfy `Send`/`Sync` requirements.
  See
  [design §4.2](./rust-multithreaded-logging-framework-for-python-design.md#42-send-and-sync-traits-for-thread-safety).

### 1.3. Configuration builders and Python parity

- [x] 1.3.1. Implement `ConfigBuilder`, `LoggerConfigBuilder`, and
  `FormatterBuilder` in Rust. See
  [configuration design §1.1](./configuration-design.md#11-rust-builder-api-design).
- [x] 1.3.2. Implement `FileHandlerBuilder` and `StreamHandlerBuilder` in Rust,
  including `HandlerBuilderTrait` build semantics. See
  [configuration design §1.3](./configuration-design.md#13-implemented-handler-builders).
- [x] 1.3.3. Enable multiple handler IDs per logger and `Arc`-shared handler
  instances. See
  [configuration design §1.1](./configuration-design.md#11-rust-builder-api-design)
  and
  [configuration design §6](./configuration-design.md#6-logger-propagation).
- [x] 1.3.4. Expose parity Python builders (`ConfigBuilder`,
  `LoggerConfigBuilder`, `FormatterBuilder`, `FileHandlerBuilder`, and
  `StreamHandlerBuilder`) via PyO3. See
  [configuration design §1.2](./configuration-design.md#12-python-builder-api-design-congruent-with-rust-and-python-schemas).
- [x] 1.3.5. Establish a baseline Rust and Python test suite for builder flows,
  including integration coverage. See
  [configuration design §7](./configuration-design.md#7-testing-and-benchmarking-coverage)
  and [rstest guide](./rust-testing-with-rstest-fixtures.md).

## 2. Handler and transport expansion

### 2.1. Formatter and handler port completion

- [x] 2.1.1. Port formatter and core handler components to Rust
      (`FemtoFormatter`,
  `FemtoStreamHandler`, and `FemtoFileHandler`). See
  [formatters and handlers port](./formatters-and-handlers-rust-port.md) and
  [design §3.4](./rust-multithreaded-logging-framework-for-python-design.md#34-handler-implementation-strategy).
- [x] 2.1.2. Complete rotating-handler coverage by adding
  `FemtoTimedRotatingFileHandler`. See
  [design §3.4](./rust-multithreaded-logging-framework-for-python-design.md#34-handler-implementation-strategy)
  and
  [design §6.3.1](./rust-multithreaded-logging-framework-for-python-design.md#631-rotating-file-handler-configuration-decisions).
- [x] 2.1.3. Implement `FemtoRotatingFileHandler` with non-blocking,
  worker-thread rotation semantics. See
  [design §6.3.1](./rust-multithreaded-logging-framework-for-python-design.md#631-rotating-file-handler-configuration-decisions)
  and
  [configuration design §1.3](./configuration-design.md#13-implemented-handler-builders).
  - [x] Expose `max_bytes` and `backup_count` in Rust builders and Python
    wrappers.
  - [x] Trigger rotation from the worker thread using UTF-8 byte accounting.
  - [x] Implement highest-to-lowest cascade renames with backup pruning.
  - [x] Add boundary tests for exact limit, overflow by one byte, and oversized
    single records.
  - [x] Verify multi-byte UTF-8 rotation checks are byte-based.
  - [x] Verify `backup_count == 0` truncates the base file without backups.
  - [x] Verify lowering `backup_count` prunes excess backups on next rollover.
  - [x] Verify Windows-safe close-and-rename behaviour.
  - [x] Assert producer non-blocking behaviour under load.

### 2.2. Network handlers

- [x] 2.2.1. Deliver `FemtoSocketHandler` with framed serialization and robust
  reconnection behaviour. See
  [socket design update](./rust-multithreaded-logging-framework-for-python-design.md#femtosockethandler-implementation-update)
  and [multithreading in PyO3](./multithreading-in-pyo3.md).
  - [x] Support TCP and Unix domain socket transports with builder and Python
    configuration parity.
  - [x] Serialize records with length-prefixed MessagePack/CBOR framing and
    enforce configurable frame limits.
  - [x] Implement backoff with jitter, retry deadline controls, and cancellation
    on shutdown.
  - [x] Map socket and serialization failures to Rust error enums and exported
    Python exceptions.
  - [x] Add `SocketHandlerBuilder` with validation and doctest coverage.
  - [x] Add Rust and Python integration tests, including CPython
    `SocketHandler` parity checks.
- [x] 2.2.2. Deliver `FemtoHTTPHandler` and `HTTPHandlerBuilder` with retry and
  parity-driven integration testing. See
  [HTTP design](./rust-multithreaded-logging-framework-for-python-design.md#femtohttphandler-design)
  and [rstest guide](./rust-testing-with-rstest-fixtures.md).

### 2.3. Concurrency controls and lifecycle

- [x] 2.3.1. Implement back-pressure controls via bounded queues and overflow
  policies. See
  [formatters and handlers port](./formatters-and-handlers-rust-port.md#femtohandler-trait-and-implementations)
  and
  [design §5.1](./rust-multithreaded-logging-framework-for-python-design.md#51-minimizing-overhead-at-the-log-call-site-the-hot-path).
- [x] 2.3.2. Implement graceful shutdown semantics for logger and handler worker
  threads. See
  [configuration design §3](./configuration-design.md#3-runtime-reconfiguration)
  and
  [logging sequence diagrams](./logging-sequence-diagrams.md#5-shutdown--orderly-shutdown-at-process-exit).
- [x] 2.3.3. Deliver batching optimization design for consumer threads. See
  <!-- markdownlint-disable-next-line MD013 -->
  [design §5.4](./rust-multithreaded-logging-framework-for-python-design.md#54-potential-for-batching-log-messages-in-consumer-threads), [design §8.1](./rust-multithreaded-logging-framework-for-python-design.md#81-suggested-implementation-roadmap),
  and
  [ADR 0004](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md).
- [ ] 2.3.4. Implement drain-loop batching and vectored I/O for file and
  stream handler consumer threads. Introduce `recv_batch` helper and
  `BatchConfig` type, modify `FemtoFileHandler` and `FemtoStreamHandler` worker
  loops, and add Criterion benchmarks. Completion criteria: batched file and
  stream throughput benchmarks show measurable improvement over single-record
  baselines. See
  [ADR 0004 phase 1](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md#phase-1-core-batch-collection-and-filestream-handler-batching).
- [ ] 2.3.5. Implement drain-loop batching for HTTP and socket handler
  consumer threads. Modify `FemtoHTTPHandler` to send batched JSON array
  payloads and `FemtoSocketHandler` to concatenate frames into combined writes.
  Add Criterion benchmarks and update the user guide. Completion criteria:
  network handler benchmarks show reduced per-record overhead and user-facing
  batching configuration is documented. See
  [ADR 0004 phase 2](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md#phase-2-network-handler-batching).
- [ ] 2.3.6. Implement drain-loop batching in the logger dispatch worker
  thread and add integration hardening. Modify the logger worker to batch
  records before handler dispatch, verify shutdown drain semantics, and add
  ordering and completeness tests under load. Completion criteria: integration
  tests confirm record ordering, completeness, and graceful shutdown with
  batched workers. See
  [ADR 0004 phase 3](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md#phase-3-logger-dispatch-batching-and-hardening).

## 3. Configuration, compatibility, and ecosystem integration

### 3.1. Backwards-compatible configuration APIs

- [x] 3.1.1. Implement `femtologging.basicConfig()` as a translation to the
  builder API. See
  [configuration design §2.1](./configuration-design.md#21-basicconfig).
- [x] 3.1.2. Implement `femtologging.dictConfig()` with schema parsing,
  constructor argument handling, ordered section processing, and validation for
  unsupported features. See
  [configuration design §2.2](./configuration-design.md#22-dictconfig).
- [x] 3.1.3. Implement `femtologging.fileConfig()` by parsing INI content in
  Rust, converting to a `dictConfig`-compatible structure in Python, and
  delegating application through `dictConfig()`. See
  [configuration design §2.3](./configuration-design.md#23-fileconfig).
- [ ] 3.1.4. Add file-based configuration support for TOML or YAML via `serde`
  as a follow-on configuration format. See
  [design §7.3](./rust-multithreaded-logging-framework-for-python-design.md#73-integration-with-application-configuration).

### 3.2. Runtime controls and structured filtering

- [x] 3.2.1. Define `FemtoFilter` and common filter implementations
  (`LevelFilter`, `NameFilter`) with builder integration. See
  [configuration design §1.1.1](./configuration-design.md#111-filters).
- [x] 3.2.2. Support dynamic log-level updates with atomic storage and expose
  `set_level()` in Python. See
  [configuration design §3](./configuration-design.md#3-runtime-reconfiguration).
- [ ] 3.2.3. Implement compile-time log-level filtering via Cargo features. See
  [design §5.1](./rust-multithreaded-logging-framework-for-python-design.md#51-minimizing-overhead-at-the-log-call-site-the-hot-path)
  and
  [design §8.1](./rust-multithreaded-logging-framework-for-python-design.md#81-suggested-implementation-roadmap).
- [x] 3.2.4. Extend runtime reconfiguration to support richer handler and filter
  mutation workflows beyond level changes. See
  [design §7.2](./rust-multithreaded-logging-framework-for-python-design.md#72-dynamic-reconfiguration)
  and
  [configuration design §3](./configuration-design.md#3-runtime-reconfiguration).
- [x] 3.2.5. Deliver Python standard library filter parity for logger and root
  filters. See
  [ADR 0003 decision outcome](./adrs/adr-0003-python-stdlib-filter-parity.md#decision-outcome--proposed-direction)
  and [configuration design §1.1.1](./configuration-design.md#111-filters).
  - [x] 3.2.5.1. Implement and verify producer-path callback filters:
    execute Python callback filters on the producer path and persist accepted
    enrichments in Rust-owned metadata. Completion criteria: unit tests confirm
    accepted enrichment persistence on records that pass filtering. See
    [ADR 0003 phase 1](./adrs/adr-0003-python-stdlib-filter-parity.md#phase-1-producer-path-callback-filter-support)
    and [configuration design §1.1.1](./configuration-design.md#111-filters).
  - [x] 3.2.5.2. Implement `dictConfig` filter factory parsing for `"()"` with
    ADR 0003 conflict rejection semantics for mixed declarative/factory forms.
    Completion criteria: parser tests cover accepted factory declarations and
    rejected mixed or ambiguous forms. See
    [ADR 0003 phase 2](./adrs/adr-0003-python-stdlib-filter-parity.md#phase-2-configuration-parity-expansion)
    and [configuration design §2.2](./configuration-design.md#22-dictconfig).
  - [x] 3.2.5.3. Add integration and concurrency tests for contextvar enrichment
    propagation and thread/async safety. Completion criteria: CI remains green
    with reproducible tests that prove propagation under concurrent and async
    execution paths. See
    [ADR 0003 phase 3](./adrs/adr-0003-python-stdlib-filter-parity.md#phase-3-conformance-and-hardening)
    and
    [configuration design §7](./configuration-design.md#7-testing-and-benchmarking-coverage).
  - [x] 3.2.5.4. Add handler-level filter attachment with producer-thread
    evaluation for direct and propagated records. Completion criteria: one
    shared handler filter can enrich records from differently named loggers
    without introducing Python work on handler threads. See
    [ADR 0003 handler follow-on](./adrs/adr-0003-python-stdlib-filter-parity.md#accepted-addendum-2026-10-14-handler-filters)
    and [configuration design §1.1.1](./configuration-design.md#111-filters).

### 3.3. Rust ecosystem integration

- [x] 3.3.1. Implement `log::Log` compatibility with level mapping,
  target-to-logger routing, flush bridging, feature gating, and Rust/Python
  integration tests. See
  [design §6.4](./rust-multithreaded-logging-framework-for-python-design.md#64-interoperability-with-the-rust-logging-ecosystem)
  and
  [design §6.4.1](./rust-multithreaded-logging-framework-for-python-design.md#641-implementation-strategy-for-loglog).
- [x] 3.3.2. Provide migration notes for `log-compat`, including when and how to
  call `setup_rust_logging()` during start-up. See
  [rust extension](./rust-extension.md#rust-log-crate-bridge).
- [x] 3.3.3. Provide a `tracing_subscriber::Layer` so femtologging handlers can
  process `tracing` spans and events. See
  [design §6.4](./rust-multithreaded-logging-framework-for-python-design.md#64-interoperability-with-the-rust-logging-ecosystem)
  and
  [Architectural Decision Record (ADR) 002 phase 2](./adrs/adr-0002-journald-and-otel-support.md#phase-2--tracing-layer-for-opentelemetry-and-more).

### 3.4. Python exception payloads and macro ergonomics

- [x] 3.4.1. Add structured exception and stack payloads for `exc_info` and
  `stack_info`, including schema versioning and Python handler
  interoperability. See
  [ADR 0001 decision](./adrs/adr-0001-python-exception-logging.md#decision) and
  [ADR 0001 schema versioning](./adrs/adr-0001-python-exception-logging.md#schema-versioning).
- [x] 3.4.2. Improve structured logging in macros to simplify context
  propagation. See
  [design §6.2](./rust-multithreaded-logging-framework-for-python-design.md#62-logging-macros-the-primary-user-interface)
  and
  [design §8.3](./rust-multithreaded-logging-framework-for-python-design.md#83-exploring-advanced-asynchronous-capabilities).
  **Note**: Fast-path optimization for empty-context merges remains as tracked
  technical debt (see
  [ExecPlan 3.4.2 — Risks](./execplans/3-4-2-improve-structured-logging-in-macros.md#risks)).

### 3.5. Message arguments and independent layout styles

Deliver familiar Python message arguments while retaining owned worker records.
Measure the caller-side cost before considering deferred conversion. The
[message formatting design](./message-interpolation-and-layout-design.md) and
[ADR 0012](./adrs/adr-0012-message-interpolation-and-layout-styles.md) define
the accepted contract; unchecked tasks may include functionality already
released in part, but are not complete.

- [x] 3.5.1. Implement the bounded Python message interpolation boundary with
  percent positional/mapping arguments, non-string messages, and explicit brace
  messages. Extend logger methods, aliases, the exception wrapper, module-level
  functions, and stubs together. Success: differential percent tests and all
  entry-point tests pass; disabled calls invoke no conversion. Require the
  pre-approved `bytebudget` dependency for checked template/output byte
  accounting and admission, with no duplicate ad hoc byte counters. Success
  also requires exact-limit, overflow, multibyte-prefix, suffix-budget, and
  failed-reservation invariants. Exercise them with generated Unicode and
  length cases in Hypothesis and generated accounting sequences in Rust
  proptest alongside fixed boundary cases. Fixed failure/truncation counters
  and retained-text bounds match the
  [call contract](./message-interpolation-and-layout-design.md#python-call-contract)
  and
  [failure model](./message-interpolation-and-layout-design.md#bounds-and-failure-model).
- [ ] 3.5.2. Verify interpolation through filters, handler snapshots,
  propagation, stdlib adapters, and bounded exception capture. Requires 3.5.1.
  Success: each observer sees final text once, adapter `args` stays empty,
  mutation after return cannot change output, and fixed and Hypothesis state
  machine weak-reference tests prove queues retain no message arguments on
  acceptance, saturation, disconnection, or shutdown. See the
  [data flow](./message-interpolation-and-layout-design.md#caller-to-worker-data-flow).
- [ ] 3.5.3. Add the compiled brace layout parser and renderer with a Rust style
  enum and Python `FormatterBuilder.with_style()`. Requires 3.5.6. Preserve the
  percent renderer. Success: pure Rust tests cover the supported named-field
  grammar, escaped braces, missing fields, rejected syntax, and one-time
  compilation. Rust proptest checks generated layouts, escaped braces, shared
  field resolution, and typed errors without panics. Unsupported styles fail
  construction, and rendered-output pytest-bdd scenarios exercise brace layouts
  through direct and registered builders. See
  [layout styles](./message-interpolation-and-layout-design.md#independent-record-layout-styles).
- [ ] 3.5.4. Wire formatter style through `dictConfig()`, `basicConfig()`, and
  `BasicConfig` fields. Requires 3.5.3, 3.5.6. Success: percent layouts with
  omitted or explicit `style="%"` and brace layouts render through both paths;
  `format` and `datefmt` work for percent `basicConfig` too. Rendered-output
  pytest-bdd scenarios cover percent and brace `dictConfig()` wiring. Defaults
  stay unchanged, invalid configurations preserve live handlers,
  explicit-handler conflicts are tested, and the baseline
  `basicConfig(format=...)` rejection has been replaced by support tests for
  percent `format` and `datefmt`; brace and style wiring remains. See
  [configuration semantics][layout-python].
- [ ] 3.5.5. Enable capability-probed argument benchmark cases and publish
  migration examples after implementation. Requires 3.5.2, 3.5.4, 3.5.7, 3.5.8,
  3.5.9, 6.2.5. Success: old releases remain explicit unsupported rows; percent
  and brace cases report caller and drained costs separately; literal
  regression gates, saturation/lifetime checks, and the full behavioural matrix
  pass. Update the README, users' guide, and release notes only for shipped
  capabilities. See
  [validation and performance acceptance](./message-interpolation-and-layout-design.md#validation-and-performance-acceptance).
- [ ] 3.5.6. Establish current percent-layout end-to-end pytest and pytest-bdd
  coverage independently of new message or brace features. Success: real output
  assertions after drain cover `datefmt`/`asctime` and invalid-date fallback,
  `d`/`f` conversions, unknown fields, stack-then-exception suffixes, `%%`,
  malformed syntax, and literal width/precision via `dictConfig()`. Exercise
  `FormatterBuilder` with stream, file, rotating, and timed-rotating handlers.
  Cover percent parser recovery with generated malformed directives and valid
  suffixes in Rust proptest. Assert reserved-name rejection at normal Python
  admission and rendering from directly constructed Rust metadata, with
  built-in fields taking precedence. Replace the brace-looking
  registration-only BDD scenario with percent rendering through
  `FormatterBuilder`, `ConfigBuilder`, and `dictConfig()`. `basicConfig()` now
  accepts percent `format` and `datefmt`, so cover their output as part of the
  percent baseline instead of pinning a rejection; no new-feature prerequisite
  belongs to this task. See [existing-layout baseline][layout-baseline].
- [ ] 3.5.7. Wire INI formatter definitions and handler references through
  `fileConfig()` to `dictConfig()` and `ConfigBuilder.with_formatter`. Requires
  3.5.3, 3.5.4, 3.5.6. Remove the guards that disable the existing parser.
  Success: percent and brace INI configurations emit the same text as their
  dict equivalents; percent/date tokens survive parsing; missing definitions,
  unsupported options/styles, and invalid brace syntax raise `ValueError`
  without replacing live configuration. See
  [configuration reachability][layout-config].
- [ ] 3.5.8. Expose compiled percent and brace layouts to Rust-only consumers.
  Requires 3.5.3, 3.5.6. Make formatter building and the compiled formatter map
  independent of the Python feature, with public result/error types; preserve
  feature gating for Python runtime application. Success: external-consumer
  tests with Python disabled build both styles directly and by registered ID,
  render records, attach layouts to native text handlers, and verify typed
  invalid-layout errors. Test retained declaration getters and equivalent
  output through the Python build path. See [Rust boundary][layout-rust].
- [ ] 3.5.9. Reject record-layout options on configured socket handlers.
  Requires 3.5.6, 3.5.7. Success: supported socket classes work via dict/INI
  with no layout. A `formatter` option raises `ValueError` naming the handler
  and option before construction or live replacement. HTTP class names raise
  the unsupported-class `ValueError` via both paths with and without a
  formatter option. Wire-payload tests confirm MessagePack for socket handlers
  and existing serialization for directly constructed HTTP handlers. See
  [network handlers][layout-network].

### 3.6. Per-handler level thresholds

Give each native handler its own minimum severity, checked by the producer
before that handler's filters and queue admission, so one logger can serve a
debug destination and an alerts destination independently. The design is
accepted in [ADR 0014](./adrs/adr-0014-per-handler-level-thresholds.md) and set
out as an implementation contract in
[RFC 0004](./rfcs/rfc-0004-per-handler-level-thresholds.md). The tasks below
follow its dependency order; the RFC's letters A to G correspond to 3.6.1 to
3.6.7. None of these tasks is complete merely because the design is accepted.

- [ ] 3.6.1. Add the shared threshold parser and `Threshold` value in
  `level/threshold.rs`, including the `NOTSET` encoding and the Python argument
  resolution, with its parser table. Success: a fixed table covers every
  accepted spelling, every accepted stdlib integer, `bool` and other types, and
  negative controls such as `1`-`4`, `6`-`9`, `15`, `55`, `WARNIN` and a padded
  `" NOTSET"`; a `proptest` property covers generated inputs and round-trips;
  `parse_or_warn` is never used. See
  [RFC 0004 Python API](./rfcs/rfc-0004-per-handler-level-thresholds.md#python-api-and-stubs)
  and
  [verification obligations](./rfcs/rfc-0004-per-handler-level-thresholds.md#verification-obligations).
- [ ] 3.6.2. Add `HandlerThreshold`, `FemtoHandlerTrait::min_level` and
  `admits_level`, the producer check before `apply_filter_chain`, and snapshot
  and `PyHandler` forwarding, with no public configuration yet. Requires 3.6.1
  for the `Threshold` type; once that shared definition exists, the producer
  seam can proceed without the full parser table. Success: the severity matrix
  of six record severities against seven threshold states admits exactly at and
  above the threshold, a `proptest` property confirms the comparison is
  monotonic, a rejected record never reaches the handler's filter chain or
  callback, and sibling and ancestor handlers are still considered. See
  [threshold state](./rfcs/rfc-0004-per-handler-level-thresholds.md#threshold-state-and-its-owner)
  and
  [producer seam](./rfcs/rfc-0004-per-handler-level-thresholds.md#producer-seam).
- [ ] 3.6.3. Add `level` fields and `const` setters to the stream, file-like,
  socket and HTTP builders and thread them through `build_inner`. Requires
  3.6.2. Success: each builder sets one threshold at construction and the
  socket and HTTP builders are reachable through Rust configuration. See
  [construction paths](./rfcs/rfc-0004-per-handler-level-thresholds.md#construction-paths)
  and [ADR 0011](./adrs/adr-0011-builder-setter-const-contract.md).
- [ ] 3.6.4. Expose the Python surface: handler `set_level()`, the `level`
  property, builder `with_level()`, `as_dict()` emission and class stubs.
  Requires 3.6.1, 3.6.2, 3.6.3. Success: `set_level()` parses before storing so
  an invalid value leaves the threshold unchanged; a shared handler observes one
  `set_level()` on both routes; `make typecheck` passes with the class stubs.
  See
  [Python API](./rfcs/rfc-0004-per-handler-level-thresholds.md#python-api-and-stubs).
- [ ] 3.6.5. Wire `dictConfig()` and `fileConfig()` handler `level` with
  validation before live replacement, leaving `basicConfig()` unchanged.
  Requires 3.6.1, 3.6.3, 3.6.4, because the routes set `level` through the
  Python builder `with_level` method that 3.6.4 adds. Success: invalid
  configurations and `set_level()` arguments leave active routing intact, and
  pytest-bdd scenarios cross every front end and assert drained output. See
  [compatibility and migration](./rfcs/rfc-0004-per-handler-level-thresholds.md#compatibility-and-migration).
- [ ] 3.6.6. Complete the verification matrix: ordering and negative controls,
  ancestor routing, concurrency, unchanged snapshot and queue-drop accounting,
  and failure isolation. Requires 3.6.2 to 3.6.5. Success: a build that moves
  the check after callbacks fails the ordering test, one that gates the logger
  fails the two-destination test, and a concurrency model — the Loom model in
  `rust_extension/src/sync/mod.rs` or an equivalent bounded model — checks the
  HT-6 happens-before edge for `set_level()` racing with emission. A stress
  test only supplements the model. See
  [verification obligations](./rfcs/rfc-0004-per-handler-level-thresholds.md#verification-obligations).
- [ ] 3.6.7. Publish benchmark evidence, release notes and guide examples.
  Requires 3.6.6. Success: benchmarks measure an omitted threshold, an enabled
  threshold, a rejected destination and fan-out with identical build and queue
  settings, no performance gain is asserted, and the handler-`level` behaviour
  change is recorded in the release notes.

### 3.7. Python call-site fields

Add bounded, per-logger opt-in capture of Python caller source fields so native
layouts and wrapped stdlib handlers can render accurate locations without
retaining frames or raw arguments. The scope is accepted in
[ADR 0015](./adrs/adr-0015-python-call-site-fields.md) and the implementation
contract is accepted in [RFC 0005](./rfcs/rfc-0005-python-call-site-fields.md).
The tasks below follow its dependency order; the RFC's letters A to G
correspond to 3.7.1 to 3.7.7. None of these tasks is complete merely because
the design is accepted.

- [ ] 3.7.1. Add the real Python boundary fixtures for frame depth and the
  frame-access probe, covering every row of the RFC depth table, module
  functions, user wrappers at `stacklevel` 1 to 3, calls through `map`, and the
  no-Python-frame cases for Rust macros, `log_compat` and `tracing_compat`.
  Success: every depth-table row reports the exact file, function and line on
  every supported CPython lane; the probe proves zero frame accesses when the
  logger is disabled or a leading non-inspecting filter rejects; a deliberately
  off-by-one depth negative control fails cleanly. See
  [frame depth per entry point](./rfcs/rfc-0005-python-call-site-fields.md#frame-depth-per-entry-point)
  and
  [verification obligations](./rfcs/rfc-0005-python-call-site-fields.md#verification-obligations).
- [ ] 3.7.2. Build the paired measurement harness for the accepted performance
  envelope: compare against the pinned pre-feature revision on a controlled
  dedicated host with a fixed frequency policy; measure rejected and accepted
  literal calls, the enabled direct caller, traversal at 1, 8 and 64 inspected
  frames, unavailable frames, exceptions plus stack capture, and saturated
  queues. Requires no earlier task. Success: at least ten paired, alternating
  runs after warm-up record raw samples and a 95% confidence interval for each
  delta; caller latency and drained throughput are reported separately with
  dropped records excluded from throughput claims; a probe confirms the
  source-field path is exercised; the 5% disabled ceiling, the stricter 3%
  disabled-hot-path gate where it applies, the 1 microsecond median and 3
  microsecond p99 enabled ceilings, and the 10% drained throughput ceiling are
  evaluated. See
  [benchmark protocol](./rfcs/rfc-0005-python-call-site-fields.md#benchmark-protocol)
  and
  [ADR 0015 performance envelope](./adrs/adr-0015-python-call-site-fields.md#performance-envelope).
- [ ] 3.7.3. Add the owned call-site ledger: `CallSite`, `BoundedText`,
  `CallSiteState`, `CallSiteBudget` and `StackLevel`, the caller walk with
  accepted failure semantics, the fixed charging order, the bounded Windows
  prefix probe and 4 KiB filename scan window, UTF-8 truncation with the marker
  counted, and surrogate replacement by U+FFFD. Requires 3.7.1 (#791) for the
  frame-boundary evidence. Success: frame access occurs only after the gates
  and at most 64 frames are inspected; ordinary frame-access exceptions become
  `Unavailable` with a lost-frame record while a non-`Exception`
  `BaseException` propagates before admission; property tests show retained
  bytes never exceed 2048 with the marker counted and the scan window
  invariant; table tests cover `<stdin>`, `.bashrc`, `...`, `a.tar.gz`,
  `hello.py`, a Windows `C:foo.py` basename of `foo.py`, the UNC share names
  `\\server\share` and `\\server\share\` (empty basename), a UNC share longer
  than 4 KiB before `\file.py` (file name), a separator-free over-4-KiB UNC
  name (scan-truncated window text), a multibyte UTF-8 name whose suffix window
  starts inside a scalar (window starts at the next complete scalar and is
  marked scan-truncated), and the over-ceiling `a.` plus 600 `b` characters
  whose module is `a`; a seeded over-budget copy is the negative control. See:
  - [owned call-site record](./rfcs/rfc-0005-python-call-site-fields.md#owned-call-site-record)
  - [walk and failure semantics](./rfcs/rfc-0005-python-call-site-fields.md#walk-and-failure-semantics)
  - [bounds, truncation and accounting](./rfcs/rfc-0005-python-call-site-fields.md#bounds-truncation-and-accounting)
- [ ] 3.7.4. Add the logger opt-in surfaces: `captures_call_site`, the Python
  `set_call_site()` method and `call_site` property, the Rust
  `LoggerConfigBuilder::with_call_site(bool)` setter, and keyword-only
  `stacklevel` on every Python logging entry point including module functions
  and `FemtoLogger.exception`. Requires 3.7.3 (#793) for the ledger and the
  walk. Success: capture defaults off and is never inherited; `stacklevel`
  outside 1 to 64 raises `ValueError` before the gate even when the logger is
  disabled; when capture is off, `stacklevel` is validated and then ignored
  without a warning and the record stays `Disabled`; when capture is enabled, a
  walk beyond the stack yields `Unavailable` without a warning; disabled
  capture and rejected calls perform no frame access; no logger or manager
  collection lock is held during Python access; stubs type-check and the
  builder setter keeps the `const` and `#[must_use]` contracts. See:
  - [opt-in policy](./rfcs/rfc-0005-python-call-site-fields.md#opt-in-policy)
  - [caller selection and `stacklevel`](./rfcs/rfc-0005-python-call-site-fields.md#caller-selection-and-stacklevel)
  - [capture seam and filter ordering](./rfcs/rfc-0005-python-call-site-fields.md#capture-seam-and-filter-ordering)
- [ ] 3.7.5. Project the owned call-site fields into native layouts,
  `record_to_dict`, the filter view and the stdlib adapter, including the
  `call_site` key with its state and truncated list. Requires 3.7.4 (#794) for
  the populated record. Success: a native layout and a wrapped stdlib formatter
  render matching captured fields after drain, including long directory paths
  and over-ceiling basenames, except that an empty captured filename maps
  `filename` and `module` to `<unknown>` in the adapter while native layouts
  keep empty values; propagation with differing parent settings and a callback
  filter inspecting the captured location behave as specified; disabled,
  unavailable and Rust-origin records retain empty or metadata fallbacks,
  `RecordMetadata.filename` shares the `CallSite.pathname` allocation, and
  `args` stays `()`; existing serializers keep their field sets. See
  [projections](./rfcs/rfc-0005-python-call-site-fields.md#projections) and
  [divergences from CPython](./rfcs/rfc-0005-python-call-site-fields.md#divergences-from-cpython).
- [ ] 3.7.6. Wire `dictConfig()` logger `call_site` keys and `fileConfig()`
  `call_site` options with validation before live replacement, reserve
  `call_site` in `RESERVED_FEMTO_KEYS`, and complete the Python stub surface.
  Requires 3.7.4 (#794) for the logger surface. Success: both configuration
  front ends round-trip `call_site` and reject invalid values without changing
  live state; an `extra` key named `call_site` raises `ValueError` through
  normal admission; `make typecheck` passes with the updated stub. See
  [reserved context keys](./rfcs/rfc-0005-python-call-site-fields.md#reserved-context-keys)
  and
  [compatibility and migration](./rfcs/rfc-0005-python-call-site-fields.md#compatibility-and-migration).
- [ ] 3.7.7. Publish documentation and release evidence: users' guide and
  picologging migration guide examples through the documentation-example
  harness, release notes for every observable compatibility change, and the
  benchmark acceptance record. Requires 3.7.1 to 3.7.6 (#791 to #796). Success:
  the examples pass the documentation-example harness; the release notes cover
  the disabled-by-default change, the `module_path` change, bounded `filename`,
  the reserved `call_site` key and the additive APIs without unimplemented
  claims; benchmark evidence meets the accepted ADR 0015 envelope and RFC 0005
  protocol. See
  [compatibility and migration](./rfcs/rfc-0005-python-call-site-fields.md#compatibility-and-migration)
  and
  [verification obligations](./rfcs/rfc-0005-python-call-site-fields.md#verification-obligations).

## 4. Verification, performance, and release readiness

### 4.1. Testing and benchmarking

- [x] 4.1.1. Establish baseline unit and integration testing across Rust and
  Python paths. See
  [design §8.1](./rust-multithreaded-logging-framework-for-python-design.md#81-suggested-implementation-roadmap)
  and
  [configuration design §7](./configuration-design.md#7-testing-and-benchmarking-coverage).
- [x] 4.1.2. Expand test coverage and start benchmarking for configuration and
  handler paths. See
  [configuration design §7](./configuration-design.md#7-testing-and-benchmarking-coverage)
  and
  [design §8.2](./rust-multithreaded-logging-framework-for-python-design.md#82-benchmarking-approach).
- [ ] 4.1.3. Benchmark directly against picologging and optimize hot paths based
  on measured bottlenecks. Expanded and superseded by
  [Phase 6](#6-performance-benchmarking-and-optimization), which formalizes the
  public comparison suite and the internal performance laboratory. References:
  - [design §8.2](./rust-multithreaded-logging-framework-for-python-design.md#82-benchmarking-approach)
  - [design §5](./rust-multithreaded-logging-framework-for-python-design.md#5-optimizing-for-performance)
  - [benchmarking and optimization design](./benchmarking-and-optimization-design.md)
- [ ] 4.1.4. Provide unit and integration tests for all remaining roadmap
  features as they land (including timed rotation, tracing, and format-level
  compile-time filtering). See
  [design §8.1](./rust-multithreaded-logging-framework-for-python-design.md#81-suggested-implementation-roadmap)
  and [rstest guide](./rust-testing-with-rstest-fixtures.md).
- [x] 4.1.5. Sweep the Rust test suites for structural quality: consolidate
  unit-test and integration-test helpers and fixtures, strengthen assertions,
  restore Cargo discovery for the heavy target, keep Loom models explicitly
  configuration-gated, and document the `make typecheck` environment and
  heavy-test workflow. See
  [developer workflow](./dev-workflow.md#commands), [developers guide](./developers-guide.md#type-checking-and-heavy-tests),
  and [rstest guide](./rust-testing-with-rstest-fixtures.md).
- [x] 4.1.6. Re-enable the Hypothesis-backed traceback property tests on the
  Python 3.15 lane once the locked Hypothesis release published CPython 3.15
  wheels, removing the temporary optional-dependency skip. See
  [developers guide](./developers-guide.md#python-test-toolchain).

### 4.2. Delivery and adoption

- [x] 4.2.1. Set up continuous integration to run Rust and Python quality gates.
  See [dev workflow §commands](./dev-workflow.md#commands) and
  [dev workflow §CI matrix](./dev-workflow.md#ci-compatibility-matrix).
- [x] 4.2.2. Produce migration guidance for existing picologging adopters,
  including API parity limits and operational differences. See
  [picologging migration guide](./picologging-migration-guide.md), [design §6.1](./rust-multithreaded-logging-framework-for-python-design.md#61-balancing-api-familiarity-with-rust-idioms)
  and
  [design §9.2](./rust-multithreaded-logging-framework-for-python-design.md#92-alignment-with-user-requirements).
- [ ] 4.2.3. Publish the femtologging package and complete user-facing
  documentation updates for shipped capabilities. See
  [design §9.3](./rust-multithreaded-logging-framework-for-python-design.md#93-call-to-actionnext-steps)
  and [user guide](./users-guide.md).

## 5. Roadmap consolidation checks

### 5.1. Migration and deduplication validation

- [x] 5.1.1. Migrate tasks from both legacy roadmap documents into this single
  roadmap. See
  [roadmap style](./documentation-style-guide.md#roadmap-task-writing-guidelines).
- [x] 5.1.2. Merge duplicate tasks across legacy documents into one canonical
  task list (for example, compile-time filtering, dynamic reconfiguration, and
  tracing integration). See
  [roadmap formatting](./documentation-style-guide.md#roadmap-formatting-conventions).
- [x] 5.1.3. Re-evaluate historical outstanding tasks against current codebase
  state and mark completed work as done. See
  [dev workflow §commands](./dev-workflow.md#commands) and
  [rust extension](./rust-extension.md#rust-log-crate-bridge).

## 6. Performance benchmarking and optimization

Phase idea: femtologging's queue-based architecture delivers lower
caller-visible latency and competitive end-to-end throughput against the
standard library `logging` module, `picologging`, and `loguru` for I/O-heavy
workloads, and the internal performance laboratory can localize and remove the
dominant consumer-side costs. Each step below validates or falsifies one part
of that hypothesis. See
[benchmarking and optimization design](./benchmarking-and-optimization-design.md).

### 6.1. Benchmark harness foundations

This step answers whether a single harness can drive every library through one
fair protocol and emit a stable result schema. It unlocks every later step.

- [x] 6.1.1. Establish the `benchmarks/femtobench` package skeleton with
  `pyproject.toml`, a pinned competitor lockfile for external packages such as
  `picologging` and `loguru`, and a `results/` artefact tree. Track standard
  library `logging` through the case matrix and Python runtime metadata rather
  than the lockfile. Success:
  `uv run python -m benchmarks.femtobench.runner --smoke` runs against a stub
  case. See
  [benchmarking design §5.1](./benchmarking-and-optimization-design.md#51-repository-structure).
- [ ] 6.1.2. Define the result schema and metadata capture in `schema.py`: the
  metrics of design §7 plus `leaderboard_role`, comparator `architecture`,
  commit SHA, Python and package versions, operating system, kernel, CPU model,
  frequency governor, Rust profile, feature flags, `RUSTFLAGS`, and filesystem
  target. Success: the schema round-trips to JSON and validates a sample record
  whose measurement boundary and comparator architecture are explicit. See
  [benchmarking design §7](./benchmarking-and-optimization-design.md#7-metrics-and-result-schema)
  and
  [benchmarking design §8](./benchmarking-and-optimization-design.md#8-measurement-protocols).
- [ ] 6.1.3. Implement the adapter base class and fairness contract in
  `adapters/base.py`: a uniform configure, warm-up, log, flush, drain, verify,
  and teardown interface, default-sink removal, colour and introspection
  disablement, and idiomatic versus parity modes. Success: a conformance test
  asserts no default handler remains attached before the measured loop and that
  parity mode normalizes sink and formatting. Requires 6.1.1. See
  [benchmarking design §5.2](./benchmarking-and-optimization-design.md#52-adapter-layer-and-the-fairness-contract)
  and
  [benchmarking design §12](./benchmarking-and-optimization-design.md#12-verification).
- [ ] 6.1.4. Integrate `pyperf` as the timing engine in `runner.py` and wrap
  `pyperf compare_to` in `compare.py`. Success: a run emits `pyperf` JSON with
  worker processes and metadata, and `compare.py` reports the t-test
  significance verdict between two runs. Requires 6.1.2. See
  [benchmarking design §5.4](./benchmarking-and-optimization-design.md#54-python-harness)
  and
  [benchmarking design §8](./benchmarking-and-optimization-design.md#8-measurement-protocols).
- [ ] 6.1.5. Add the `bench-smoke`, `bench-python`, `bench-rust`, and
  `bench-compare` Makefile targets and a CI smoke job. Success:
  `make bench-smoke` runs in CI within the existing gate budget and fails on a
  correctness mismatch. Requires 6.1.1, 6.1.4. See
  [benchmarking design §5.1](./benchmarking-and-optimization-design.md#51-repository-structure)
  and
  [benchmarking design §11](./benchmarking-and-optimization-design.md#11-regression-policy-and-reporting).

### 6.2. Public comparison suite: v0 adapters and cases

This step delivers the narrow but meaningful v0 leaderboards for caller-visible
cost and end-to-end completion across the core comparators. Requires 6.1.

- [ ] 6.2.1. Implement the standard library adapters (`stdlib_logging`,
  `stdlib_queue`) with `QueueHandler`/`QueueListener` drain-and-stop semantics.
  Requires 6.1.3. See
  [benchmarking design §4](./benchmarking-and-optimization-design.md#4-comparison-targets).
- [ ] 6.2.2. Implement the `loguru` adapters (`loguru_sync`, `loguru_enqueue`),
  including preconfigured-sink removal and a `logger.complete()` drain.
  Requires 6.1.3. See
  [benchmarking design §4](./benchmarking-and-optimization-design.md#4-comparison-targets)
  and
  [benchmarking design §3](./benchmarking-and-optimization-design.md#3-benchmark-philosophy-three-leaderboards).
- [ ] 6.2.3. Implement the `picologging` adapters (`picologging_sync`,
  `picologging_queue`) with per-interpreter availability probing that logs a
  skip rather than omitting the row silently. Requires 6.1.3. See
  [benchmarking design §4](./benchmarking-and-optimization-design.md#4-comparison-targets)
  and
  [benchmarking design §12](./benchmarking-and-optimization-design.md#12-verification).
- [ ] 6.2.4. Implement the `femtologging` adapter (default handler model) and
      the
  null, counting, and slow sinks plus a loopback socket server. Requires 6.1.3.
  See
  [benchmarking design §5.1](./benchmarking-and-optimization-design.md#51-repository-structure).
- [ ] 6.2.5. Implement the v0 case set: `disabled_literal`, `disabled_args`,
  `enabled_literal_null`, `enabled_args_null`, file with one, eight, and
  thirty-two threads in synchronous and queue modes, `burst_then_flush`,
  `slow_consumer_saturation`, and the `basicConfig`, `dictConfig`, and builder
  configuration cases. Argument cases must report an explicit unsupported
  capability skip for current femtologging, whose methods reject message
  arguments with `TypeError`; preformatted-string baselines remain separate.
  Success: v0 produces caller-latency and drained-throughput tables for every
  v0 comparator, with zero drops outside the saturation case. Requires 6.2.1,
  6.2.2, 6.2.3, 6.2.4. See
  [benchmarking design §9](./benchmarking-and-optimization-design.md#9-concrete-benchmark-groups).

### 6.3. Public comparison suite: full workload matrix

This step extends coverage to the full dimension matrix and both run modes,
answering how `femtologging` compares across realistic handlers and
concurrency. Requires 6.2.

- [ ] 6.3.1. Add the remaining workload cases: structured fields, context stack,
  filter accept and reject, exception logging, stack info, socket
  serialization, and sustained logging. See
  [benchmarking design §6](./benchmarking-and-optimization-design.md#6-benchmark-dimensions)
  and
  [benchmarking design §9](./benchmarking-and-optimization-design.md#9-concrete-benchmark-groups).
- [ ] 6.3.2. Add the handler progression: stream to a non-terminal sink, file on
  `tmpfs` and disk, rotating file without and with rollover, socket over TCP
  and Unix domain sockets, and the slow-sink simulation. See
  [benchmarking design §6](./benchmarking-and-optimization-design.md#6-benchmark-dimensions).
- [ ] 6.3.3. Parametrize concurrency over 1, 2, 4, 8, 16, 32, and twice the
  logical CPU count, with both fixed-total and fixed-per-producer variants. See
  [benchmarking design §6](./benchmarking-and-optimization-design.md#6-benchmark-dimensions).
- [ ] 6.3.4. Implement the `femtologging` configuration sweep over queue
  capacity, batch capacity, flush policy, formatter, timestamp mode, and
  overflow policy. See
  [benchmarking design §6](./benchmarking-and-optimization-design.md#6-benchmark-dimensions).
- [ ] 6.3.5. Run idiomatic and parity modes and emit the `summary.md` report
      with
  a per-table benchmark-meaning note. Success: each leaderboard table carries
  its measurement-boundary caption and no table mixes caller latency with
  end-to-end work. See
  [benchmarking design §11.2](./benchmarking-and-optimization-design.md#112-reporting).

### 6.4. Internal performance laboratory

This step localizes consumer-side cost with Criterion microbenchmarks across
the feature matrix. It may proceed in parallel with step 6.2.

- [ ] 6.4.1. Add `[[bench]]` entries with `harness = false` and the `hot_path`
  bench covering the level check and record creation. Success: the bench builds
  and runs under `--features python`. See
  [benchmarking design §5.5](./benchmarking-and-optimization-design.md#55-rust-internal-laboratory)
  and
  [benchmarking design §9.1](./benchmarking-and-optimization-design.md#91-group-a-disabled-hot-path).
- [ ] 6.4.2. Add the `formatter` bench: literal, two-argument, four-field
  structured, short exception, chained exception, and stack-info formatting. See
  [benchmarking design §10.2](./benchmarking-and-optimization-design.md#102-playbook-by-failing-benchmark).
- [ ] 6.4.3. Add the `channel` bench: single-producer and n-producer send under
  varied capacity and contention. See
  [benchmarking design §5.5](./benchmarking-and-optimization-design.md#55-rust-internal-laboratory).
- [ ] 6.4.4. Add the `file_worker` and `batching` benches sweeping batch
  capacity, producer threads, message size, and sink, measuring syscalls per
  record, flush latency, shutdown drain latency, and p99 caller latency.
  Success: results indicate whether contiguous batch writes precede
  `write_vectored`. Requires 6.4.1. See
  [benchmarking design §9.4](./benchmarking-and-optimization-design.md#94-group-d-file-batching)
  and
  [ADR 0004 phase 1](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md#phase-1-core-batch-collection-and-filestream-handler-batching).
- [ ] 6.4.5. Add the `socket_worker` bench: MessagePack serialization into a
  reusable buffer without I/O, loopback write with prebuilt frames, and the
  combined path. See
  [benchmarking design §9.5](./benchmarking-and-optimization-design.md#95-group-e-socket-handler).

### 6.5. Saturation, backpressure, and soak diagnostics

This step characterizes tail behaviour and memory under stress, where pleasant
averages hide catastrophe. Requires 6.2.

- [ ] 6.5.1. Implement the Group F saturation cases with drops, blocked time,
  drain time, and recovery metrics, wiring `femtologging`'s dropped-record
  count into the result schema. See
  [benchmarking design §9.6](./benchmarking-and-optimization-design.md#96-group-f-saturation-and-backpressure).
- [ ] 6.5.2. Capture slow-sink comparator behaviour, including `loguru`
  `enqueue=True` unbounded-memory growth, reported rather than tuned away.
  Requires 6.2.2. See
  [benchmarking design §9.6](./benchmarking-and-optimization-design.md#96-group-f-saturation-and-backpressure).
- [ ] 6.5.3. Implement the soak test: ten minutes, a fixed rate below drain
  capacity with periodic bursts above it, sampling resident set size each
  second. Success: `femtologging` shows no monotonic unbounded growth. See
  [benchmarking design §10.2](./benchmarking-and-optimization-design.md#102-playbook-by-failing-benchmark).

### 6.6. Regression gating and reporting

This step makes regressions fail the build against rolling, per-machine
baselines. Requires 6.1 and 6.2.

- [ ] 6.6.1. Implement the per-class regression gates of Table 5, consuming the
  `pyperf` significance verdict, with always-fail behaviour on drops and
  correctness mismatch. See
  [benchmarking design §11.1](./benchmarking-and-optimization-design.md#111-regression-gates).
- [ ] 6.6.2. Implement rolling per-machine-class baselines and raw-artefact
  retention; never compare across machine classes. See
  [benchmarking design §11.1](./benchmarking-and-optimization-design.md#111-regression-gates).
- [ ] 6.6.3. Publish trend lines by commit so that a slow creep is caught before
  it becomes a swamp. See
  [benchmarking design §11](./benchmarking-and-optimization-design.md#11-regression-policy-and-reporting).

### 6.7. Benchmark-guided optimization

This step converts measured bottlenecks into kept changes through a strict
measure-hypothesize-change-rerun loop. Requires 6.4 and 6.6.

- [ ] 6.7.1. Adopt the optimization pull-request evidence template (case, before
  and after, relative change, significance, correctness, memory, complexity,
  and workload rationale) as a contribution requirement. See
  [benchmarking design §10.1](./benchmarking-and-optimization-design.md#101-the-loop).
- [ ] 6.7.2. Implement contiguous batch-buffer writes for the file and stream
  handlers where Group D shows benefit, and decide on `write_vectored` from
  measured data. Requires 6.4.4. References:
  - [benchmarking design §9.4](./benchmarking-and-optimization-design.md#94-group-d-file-batching)
  - [ADR 0004](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md)
  - Roadmap item 2.3.4.
- [ ] 6.7.3. Apply lazy metadata and an inline small map for the common
  zero-to-four-field record where Group B shows allocation cost. Requires
  6.4.1. See
  [benchmarking design §10.2](./benchmarking-and-optimization-design.md#102-playbook-by-failing-benchmark).
- [ ] 6.7.4. Tune channel capacity and batch-drain settings where Group C, Group
  D, and the channel bench show contention; retain `crossbeam-channel` absent a
  measured loss. Requires 6.4.3, 6.4.4. See
  [benchmarking design §2.1](./benchmarking-and-optimization-design.md#21-goals)
  and
  [ADR 0004](./adrs/adr-0004-batching-optimizations-in-consumer-threads.md).

[layout-baseline]: ./message-interpolation-and-layout-design.md#existing-layout-baseline-before-new-features

[layout-config]: ./message-interpolation-and-layout-design.md#configuration-reachability

[layout-rust]: ./message-interpolation-and-layout-design.md#rust-boundary-and-migration

[layout-network]: ./message-interpolation-and-layout-design.md#network-handlers

[layout-python]: ./message-interpolation-and-layout-design.md#text-handlers-and-python-configuration
