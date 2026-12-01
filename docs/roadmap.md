# Femtologging roadmap

This roadmap consolidates the previous implementation and configuration
roadmaps into one execution plan. Tasks are grouped by strategic phase,
workstream, and measurable execution units, with citations to design sources
where applicable.

New phases follow Goals, Ideas, Steps, and Tasks (GIST): a phase carries a
testable idea, steps answer delivery questions, and tasks define review-sized
changes with observable acceptance evidence. The roadmap promises no dates or
durations. The [primary design][primary-design] records the architecture;
[RFCs and ADRs][proposal-index] distinguish proposed contracts from accepted
decisions and implemented behaviour.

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
the proposed contract; these tasks do not describe released functionality.

- [ ] 3.5.1. Implement the bounded Python message interpolation boundary with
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
  `basicConfig(format=...)` rejection test becomes a support test when this
  implementation lands. See [configuration semantics][layout-python].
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
  `FormatterBuilder`, `ConfigBuilder`, and `dictConfig()`. Pin current
  `basicConfig(format=...)` rejection as `TypeError`; no new-feature
  prerequisite or runtime change belongs to this task. See
  [existing-layout baseline][layout-baseline].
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

- [ ] 6.1.1. Establish the `benchmarks/femtobench` package skeleton with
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

## 7. Structured logging

Phase idea: applications can reuse operation fields and task context, then
select typed JSON or readable key/value output through femtologging's existing
configuration model. The idea fails if field values depend on binding time,
worker scheduling, or formatter choice, or if adoption requires a second
configuration system. Explicit stdlib ingress extends the same output contract
to dependency logs without taking ownership of their registry.

[RFCs 0002-0006][structured-proposals] and [ADR 0014][stdlib-policy] define the
proposed scope. Every task below remains unimplemented in this roadmap entry;
document approval, implementation, verification, and release are separate
states. Existing phases retain their identifiers and completion status.
Recursive values, arbitrary serializers, flat JSON, colours, vendor schemas,
and configurable precedence remain deferred under the RFCs' non-goals.

### 7.1. Preserve scalar values from capture to delivery

This step answers whether the existing record pipeline can retain scalar types
without unbounded object retention or unintended wire changes. Its result
unlocks binding, context enrichment, and native structured rendering. See
[RFC 0002: proposed design][typed-design].

- [ ] 7.1.1. Introduce the owned scalar representation and migrate the native
  field map, record views, formatter lookups, and existing consumers together.
  Preserve HTTP and MessagePack string projections through the single map;
  introduce no old/new source API switch. Success: all feature builds use the
  same representation, scalar projections match existing wire fixtures, and
  retained scalar text counts towards the field budget. Include `FIELD-V2` and
  `FIELD-V4` evidence. See [RFC 0002: capture and ownership][typed-capture] and
  [output projections][typed-projections].
- [ ] 7.1.2. Preserve Python scalar values in `extra`, `log_context()`, callback
  enrichment, and Python record exports. Requires 7.1.1. Success: exact scalar
  types, integer endpoints, finite floats, null, reserved keys, and UTF-8
  budgets satisfy `FIELD-V1` and `FIELD-V3`; generated collisions charge only
  final winning values. Invalid explicit fields still raise before the level
  gate, while invalid enrichment follows its contained-error contract. Update
  stubs and affected source consumers atomically. See
  [RFC 0002: scalar representation][typed-scalars] and
  [admission and bounds][typed-admission].
- [ ] 7.1.3. Extend Rust scoped fields and the `log` and `tracing` bridges to
  the scalar model. Requires 7.1.1. Success: native scalar capture remains
  independent of Python, bridge admission preserves whole scalar values, and
  unsupported or oversized bridge values follow the documented loss policy.
  Exercise both bridge feature gates and the source-specific legacy text
  projections with `FIELD-V1`, `FIELD-V3`, and `FIELD-V4`. See
  [RFC 0002: capture and ownership][typed-capture] and
  [output projections][typed-projections].

### 7.2. Reuse operation and request context through ordinary log calls

This step answers whether explicit logger identity and ambient execution
context compose predictably under concurrency and reconfiguration. It informs
the combined output matrix without requiring message interpolation or callsite
work to land first. See [RFC 0003: proposed design][binding-design] and
[RFC 0004 §3][context-design].

- [ ] 7.2.1. Add immutable `BoundLogger` views, `bind()`, `unbind()`, and
  forwarding of the underlying logging methods and `isEnabledFor()`. Requires
  7.1.2. Success: both binding-position examples emit `foo="123"`, per-call
  fields win, unbinding reveals ambient defaults, and derived views preserve
  siblings. `BIND-V1` through `BIND-V3` also verify live reconfiguration,
  constant registry size, and producer snapshots after scope exit. Forward the
  message signature currently implemented; integrate 3.5.1 when available
  without adding a separate interpolation path. See
  [RFC 0003: fixed field precedence][binding-precedence] and
  [shared logger state][binding-state].
- [ ] 7.2.2. Add `extra` to native and wrapped `exception()` calls and their
  bound equivalents. Requires 7.2.1. Success: `BIND-V4` covers omitted and
  explicit falsy `exc_info`, below-threshold invalid fields, and matching
  unbound/bound return contracts. Reconcile the sentinel wrapper with 3.5.1 if
  that work has landed. See
  [RFC 0003: logging methods and errors][binding-calls].
- [ ] 7.2.3. Add `ContextVarFilter` using the existing callback-filter builder.
  Requires 7.1.2. Success: `CV-V1` through `CV-V5` demonstrate explicit
  variable identity, defaults and unset variables, null preservation, producer
  capture, deterministic bounded omission, and logger/handler attachment
  semantics. Concurrent tasks observe their own selected values; the helper
  fills absent fields only. See [RFC 0004 §§3.1-3.4][context-design] and
  [verification obligations][context-verification].

### 7.3. Select JSON or key/value output through existing configuration

This step answers whether applications can switch output formats without
changing field semantics or introducing Python callbacks on native rendering
paths. Direct attachment unlocks usable output first; shared configuration then
makes the same capabilities available through established entry points. See
[RFC 0005 §3][json-interface] and [RFC 0006 §3][kv-interface].

- [ ] 7.3.1. Implement native `JsonFormatter` and direct text-handler
  attachment, including Python recognition of its native formatter type.
  Requires 7.1.1 and 7.1.2. Success: `JSON-02` through `JSON-05` produce the
  versioned envelope, exact admitted scalar values, structured exception
  payloads, one physical line, and bounded valid diagnostic envelopes. Include
  escaping, output-limit, and unknown-payload controls from `JSON-V1` through
  `JSON-V3`, plus the direct-attachment native-path probe from `JSON-V4`; later
  configuration tasks complete its other routes. See
  [RFC 0005 §§3.2-3.4][json-envelope] and
  [verification obligations][json-verification].
- [ ] 7.3.2. Implement native `KeyValueFormatter` and direct text-handler
  attachment, including typed `key_order` construction. Requires 7.1.1 and
  7.1.2. Success: scalar and string spellings remain distinguishable, keys have
  deterministic order, controls cannot inject header lines, and native
  traceback rendering respects the output cap. Include `KV-V1` through `KV-V3`
  evidence and the direct-attachment portion of `KV-V4`; later configuration
  tasks complete its other routes. See [RFC 0006 §§3.2-3.4][kv-rendering] and
  [verification obligations][kv-verification].
- [ ] 7.3.3. Register both native formatters by name through `ConfigBuilder`
  and the built-in `dictConfig()` class allowlist. Requires 7.3.1 and 7.3.2.
  Success: direct and named configurations emit equivalent records; unknown
  classes, options, and layout conflicts fail before replacing live state.
  `allow_factories=False` accepts built-ins without imports or callbacks.
  Complete the named/dictionary portions of `JSON-V4` and `KV-V4` under
  configuration gaps `JSON-G2` and `KV-G2`. See [RFC 0005 §3.1][json-interface]
  and [RFC 0006 §3.1][kv-interface].
- [ ] 7.3.4. Add explicit formatter objects to `basicConfig()` and
  `BasicConfig`. Requires 7.3.1 and 7.3.2. Success: both renderers work through
  one-call setup; explicit layout or `handlers` conflicts preserve live
  configuration; default text output remains unchanged. Reconcile with 3.5.4
  when its layout arguments land, and keep `format="json"` a layout string
  rather than a selector. See [RFC 0005 §3.1][json-interface] and
  [RFC 0006 §3.1][kv-interface].
- [ ] 7.3.5. Carry the built-in formatter definitions through `fileConfig()`
  after its formatter-section support exists. Requires 3.5.7 and 7.3.3.
  Success: supported INI and dictionary definitions select the same native
  formatters; unsupported keys fail without partial configuration. Existing
  HTTP and MessagePack payloads retain their own serializers, with configured
  network-handler rejection consistent with 3.5.9. See
  [RFC 0005 §3.1][json-interface] and
  [compatibility and migration][json-compatibility].

### 7.4. Route third-party stdlib records explicitly

This step answers whether dependency logs can share the structured outputs
while preserving source identity, both systems' gates, and host ownership. Its
policy and capture contract must settle before ingress implementation; the
native structured-logging slices can proceed independently. See
[ADR 0014: proposed direction][stdlib-direction].

- [ ] 7.4.1. Resolve ADR 0014's proposed policy and write the ingress RFC it
  requires. Success: the accepted documents define the public constructor,
  native import schema, capture bounds, cached exception-text representation,
  and evidence for `STDLIB-01` through `STDLIB-08`. Record the custom-severity
  limitation and deterministic ingress field-admission policy explicitly. The
  ADR alone does not authorize inventing those missing interfaces during
  implementation. See
  [ADR 0014: outstanding decisions and handoff][stdlib-handoff].
- [ ] 7.4.2. Add the native source-preserving import boundary and private
  queue-surviving routing provenance, including outbound adapter translation.
  Requires 7.4.1 and 7.1.2. Success: the import portions of `STDLIB-V2` and
  `STDLIB-V4` demonstrate a fixed dispatch target, original metadata, owned
  exception capture, constant registry size, and a marker that survives a real
  queue without entering rendered fields. This proves provenance transport
  only; 7.4.3 completes the public ingress and `STDLIB-V6` cycle and
  adapter-lifecycle obligations. See [ADR 0014: source capture][stdlib-capture]
  and [failure, provenance, and lifecycle][stdlib-lifecycle], plus the accepted
  ingress RFC from 7.4.1.
- [ ] 7.4.3. Implement the opt-in stdlib handler on the accepted import
  boundary. Requires 7.4.2. Success: `STDLIB-V1`, `STDLIB-V3`, `STDLIB-V5`, and
  `STDLIB-V6` verify exact numeric severity mapping, distinct source and
  destination gates, bounded omission/drop diagnostics, cycle rejection,
  unchanged source records, and independent adapter closure. Installation
  changes neither registry's configuration implicitly. See
  [ADR 0014: ownership and dispatch][stdlib-dispatch],
  [severity policy][stdlib-levels], and
  [verification obligations][stdlib-verification].

### 7.5. Establish the combined operational contract

This step answers whether the independently delivered features remain
consistent when applications combine context, configuration, asynchronous
delivery, and ingress. Its results determine adoption guidance and quantify
cost without claiming an unmeasured speedup. See the RFC verification
obligations and [benchmarking design §12][benchmark-verification].

- [ ] 7.5.1. Add the end-to-end structured-logging interaction matrix.
  Requires 7.1.3, 7.2.2, 7.2.3, 7.3.3, 7.3.4, 7.3.5, and 7.4.3. Success: parsed
  JSON and key/value output agree for equivalent handler snapshots across
  direct, named, dictionary, and INI configuration; exercise nested/concurrent
  contexts, delayed workers, exceptions, propagation, handler snapshots,
  reconfiguration, and stdlib ingress. Include native-only and supported
  ordinary/free-threaded Python builds, plus explicit unsupported-feature
  reporting. Complete `JSON-V4`, `JSON-V5`, and `KV-V4` across the finished
  routes. This task covers interactions beyond any single implementation PR;
  routine unit and property checks remain in their owning tasks. See
  [RFC 0003: verification][binding-verification],
  [RFC 0004 §5][context-verification], [RFC 0005 §5][json-verification],
  [RFC 0006 §5][kv-verification], and
  [ADR 0014 verification][stdlib-verification].
- [ ] 7.5.2. Extend the structured-field and formatter benchmarks with bound
  views, selected context variables, JSON, key/value output, and ingress.
  Requires 6.3.1, 6.4.2, 7.5.1. Success: reports separate caller latency,
  allocation, drained throughput, and drops; compare equivalent fields and
  sinks, record build/environment metadata, and report unsupported capabilities
  rather than silently skipping them. Use existing benchmark protocols and
  regression policy; adopt no new numerical claim without evidence. See
  [RFC 0002: verification][typed-verification] and
  [benchmarking design §§8-11][benchmark-protocols].
- [ ] 7.5.3. Publish the implemented API, migration guide, and adoption
  examples after the combined contract passes. Requires 7.5.1 and 7.5.2.
  Success: executable examples cover reusable bound fields, request scopes,
  `ContextVarFilter`, both formatters, and explicit stdlib installation;
  release notes identify typed callback changes, new admission errors, and
  unchanged wire schemas. Promote RFC/ADR status only through the actual review
  process and record implementation evidence separately. See
  [RFC 0002: compatibility and migration][typed-migration],
  [RFC 0003: compatibility and migration][binding-migration], and
  [ADR 0014: consequences and compatibility][stdlib-compatibility].

Planning basis: this phase follows the
[roadmap conventions at the inspected documentation-skills revision][roadmap-conventions]
and the RFC requirement and gap identifiers above. A receiving execution plan
must name accepted design revisions, its task dependencies, and the commands
that discharge the relevant verification obligations. The `execplans` skill and
its template were unavailable during this documentation review; execution
planning must inspect the current repository instructions before use. This
phase supplies no completed execution plan or runtime verification evidence.

[primary-design]: ./rust-multithreaded-logging-framework-for-python-design.md
[proposal-index]: ./contents.md#structured-logging-proposals
[structured-proposals]: ./contents.md#structured-logging-proposals
[typed-design]: ./rfcs/rfc-0002-typed-structured-fields.md#proposed-design
[typed-capture]: ./rfcs/rfc-0002-typed-structured-fields.md#capture-and-ownership
[typed-scalars]: ./rfcs/rfc-0002-typed-structured-fields.md#scalar-representation
[typed-admission]: ./rfcs/rfc-0002-typed-structured-fields.md#admission-and-bounds
[typed-projections]: ./rfcs/rfc-0002-typed-structured-fields.md#output-projections
[typed-verification]: ./rfcs/rfc-0002-typed-structured-fields.md#verification-obligations
[typed-migration]: ./rfcs/rfc-0002-typed-structured-fields.md#compatibility-and-migration
[binding-design]: ./rfcs/rfc-0003-bound-loggers.md#proposed-design
[binding-precedence]: ./rfcs/rfc-0003-bound-loggers.md#fixed-field-precedence
[binding-state]: ./rfcs/rfc-0003-bound-loggers.md#shared-logger-state-and-record-ownership
[binding-calls]: ./rfcs/rfc-0003-bound-loggers.md#logging-methods-and-errors
[binding-verification]: ./rfcs/rfc-0003-bound-loggers.md#verification-obligations
[binding-migration]: ./rfcs/rfc-0003-bound-loggers.md#compatibility-and-migration
[context-design]: ./rfcs/rfc-0004-contextvar-filter.md#3-proposed-design
[context-verification]: ./rfcs/rfc-0004-contextvar-filter.md#5-verification-obligations
[json-interface]: ./rfcs/rfc-0005-json-formatter.md#31-public-interface-and-configuration
[json-envelope]: ./rfcs/rfc-0005-json-formatter.md#32-envelope-and-scalar-values
[json-verification]: ./rfcs/rfc-0005-json-formatter.md#5-gaps-and-verification-obligations
[json-compatibility]: ./rfcs/rfc-0005-json-formatter.md#4-compatibility-and-migration
[kv-interface]: ./rfcs/rfc-0006-key-value-formatter.md#31-interface-and-registration
[kv-rendering]: ./rfcs/rfc-0006-key-value-formatter.md#32-header-and-field-ordering
[kv-verification]: ./rfcs/rfc-0006-key-value-formatter.md#5-gaps-and-verification-obligations
[stdlib-policy]: ./adrs/adr-0014-third-party-stdlib-logging.md
[stdlib-direction]: ./adrs/adr-0014-third-party-stdlib-logging.md#proposed-direction
[stdlib-handoff]: ./adrs/adr-0014-third-party-stdlib-logging.md#outstanding-decisions-and-handoff
[stdlib-dispatch]: ./adrs/adr-0014-third-party-stdlib-logging.md#ownership-and-dispatch
[stdlib-levels]: ./adrs/adr-0014-third-party-stdlib-logging.md#severity-policy
[stdlib-capture]: ./adrs/adr-0014-third-party-stdlib-logging.md#source-capture-and-field-admission
[stdlib-lifecycle]: ./adrs/adr-0014-third-party-stdlib-logging.md#failure-provenance-and-lifecycle
[stdlib-verification]: ./adrs/adr-0014-third-party-stdlib-logging.md#verification-obligations
[stdlib-compatibility]: ./adrs/adr-0014-third-party-stdlib-logging.md#consequences-and-compatibility
[benchmark-verification]: ./benchmarking-and-optimization-design.md#12-verification
[benchmark-protocols]: ./benchmarking-and-optimization-design.md#8-measurement-protocols
[roadmap-conventions]: https://github.com/leynos/df12-documentation-skills/blob/31eca2ba632481ab08b014e085392a750dfd5db1/skills/roadmap-doc/references/conventions.md

[layout-baseline]: ./message-interpolation-and-layout-design.md#existing-layout-baseline-before-new-features

[layout-config]: ./message-interpolation-and-layout-design.md#configuration-reachability

[layout-rust]: ./message-interpolation-and-layout-design.md#rust-boundary-and-migration

[layout-network]: ./message-interpolation-and-layout-design.md#network-handlers

[layout-python]: ./message-interpolation-and-layout-design.md#text-handlers-and-python-configuration
