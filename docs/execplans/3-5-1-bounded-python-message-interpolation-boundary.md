# Implement the bounded Python message interpolation boundary (3.5.1)

Status: APPROVED (2026-12-07) — the implementation and every deterministic gate
are complete, every hosted-assessment repair round has been applied, and the
current assessment finds no outstanding production correctness defect. The
maintainer authorized a budget exception raising the line ceiling to 7,000 (see
Tolerances) and accepted the substitute chunk evidence and the indicative cost
comparison (Decision log D5–D7). The PR may proceed to readiness and merge.

Branch: `3-5-1-bounded-python-message-interpolation-boundary`.

This ExecPlan is a living document. Keep Constraints, Tolerances, Risks,
Progress, Surprises & discoveries, Decision log, Outcomes & retrospective,
Conformance basis, and Verification plan current at every milestone.

## Purpose / big picture

Femtologging moves logging I/O to Rust workers. Today Python callers must
supply a string: `logger.info("user %s", "Ada")` raises `TypeError`. After this
work, that call produces `user Ada` as the record message. Explicit
`message_style="{"` permits `logger.info("user {}", "Ada", message_style="{")`.
Non-string messages convert on the caller, once. Disabled calls perform no
message conversion. Workers still receive an owned Rust string.

This plan implements only roadmap item 3.5.1. It does not implement brace
record layouts, configuration style wiring, Rust formatter construction,
network formatter restrictions, or the release benchmark workstream. Those
remain separate items 3.5.3–3.5.9. Item 3.5.2 retains the comprehensive filter,
propagation, adapter, queue-lifetime, and Hypothesis state-machine matrix;
focused integration checks required to make this boundary safe belong here.

## Constraints

Implementation starts only after explicit user approval. This planning PR adds
the plan and proposed implementation notes, not runtime code, dependency
changes, executable guide examples, or a completed roadmap checkbox.

Preserve the call and failure contracts in
[the message design](../message-interpolation-and-layout-design.md) and
[ADR 0012](../adrs/adr-0012-message-interpolation-and-layout-styles.md).
Message syntax is independent of record layout. Native Rust macros and bridges,
record schemas, serializers, exception budgets, context budgets, filter order,
queue admission, and return semantics stay unchanged. A returned rendering is
not a delivery acknowledgement.

Use the approved `bytebudget` crate for checked byte quantities and admission.
Do not copy the existing traceback byte counter into the message boundary or
introduce saturating/ad hoc byte accounting. The argument-count and recursion
controls are separate non-byte controls. No Python message objects, argument
containers, or diagnostics enter queued records. No logger, manager, handler,
or queue lock may span Python callbacks or temporary-reference cleanup.

Keep existing positional-only parameters, keywords, aliases, and return types.
Add only message arguments, `message_style`, and the two specified counters. Do
not add unrelated exception-wrapper keywords or new module-level aliases. Keep
every code file at most 400 lines; extract cohesive modules where needed. Use
documented, typed Rust errors and safe APIs; do not add unsafe code merely to
access Python string storage. Preserve all supported feature lanes.

The authorized dependency additions are `bytebudget` and the requested Rust
test tools `rstest-bdd`, its macros companion, and `insta`, plus
development-only `pyperf==2.10.0` for the bounded cost experiment. Python
already has pytest, pytest-bdd, Hypothesis, and Syrupy; Rust has rstest and
proptest. Use caret requirements in Cargo manifests and commit the resolved
lockfile. No new production Python dependency or proof framework is authorized
by this plan.

## Context and orientation

The inspected baseline is `f77b4c2bc3ef947f0c7fccaac5211ca521582bb7`. All paths
below are relative to the repository root. Recheck these locations if the
implementation branch is rebased.

`rust_extension/src/logger/convenience_methods.rs::FemtoLogger::py_log` merges
and validates context/`extra`, checks disabled state and level, validates
`exc_info`, creates `FemtoLogRecord`, then invokes `log_record_with_capture`.
The `log_method!` macro generates convenience methods; `py_exception_impl`
backs the Python exception wrapper. These currently accept `&str` messages.

`femtologging/_compat.py::_exception_wrapper` preserves omitted `exc_info`
versus explicit falsy values. Update its forwarding together with native
methods. `rust_extension/src/convenience_functions.rs::log_at_level` serves
module-level `debug`, `info`, `warn`, and `error`. It currently captures source
location before the logger's acceptance check. Move that capture after the gate
while retaining the user call site's location and keyword-only `name`.

`rust_extension/src/logger/producer/mod.rs::log_record_with_capture` preserves
filter ordering, deferred exception traversal, synchronous rendering, and
owned-record dispatch. Reuse it rather than building a parallel producer.
`rust_extension/src/logger/mod.rs` owns atomic diagnostic counters;
`rust_extension/src/logger/python_api.rs` exposes them. Follow that pattern for
`message_format_errors` and `message_truncations`, including constructors and
read-only stub declarations.

`femtologging/_femtologging_rs.pyi` declares logger methods, the exception
entry point, and `_NamedLogFn` for module exports. `femtologging/__init__.py`
re-exports native functions. Inventory actual aliases from these surfaces;
extend existing aliases without inventing a logger `warn` method.

Existing Python tests include `tests/test_logger.py`,
`tests/test_convenience_methods.py`, `tests/test_exception_capture_limits.py`,
and `tests/test_exception_capture_properties.py`. Reuse fixtures and isolate
new cases in small message-focused modules. Re-entrant finalizer tests already
have subprocess support in `tests/reentrant_finalizer_support.py` and
`tests/fixtures/scenario_support.py`; reuse its completion marker and timeout
instead of risking a deadlocked pytest process.

The manifest uses PyO3 0.30.1, rstest 0.28, and proptest 1; Python uses pytest
9.1.1, pytest-bdd 9.0.0, and Hypothesis 6.x. `bytebudget`, `rstest-bdd`, and
`insta` are not yet configured. Rust 1.99.1 is pinned and Linux builds use
`mold`. No Polonius override was found in the toolchain/configuration files;
borrow-checker posture remains unknown until needed, and this design requires
no borrow-checker workaround. Existing `make test` runs native, Python,
log-compat, and tracing-compat lanes plus pytest and doctests.

The size survey includes three Rust entry/producer areas, logger state and
accessors, Python wrapper/stubs, new conversion/accounting modules, and both
languages' unit, property, behavioural, and snapshot tests. The completed
[exception-boundary plan](issue-442-bound-exception-payload-capture-and-contain-user-defined-stringification.md)
is an ownership/capture precedent, not a byte-accounting implementation to
copy. The completed
[filter-parity plan](3-2-5-python-standard-library-filter-parity.md) used a
combined 25-file/1,200-net-line tolerance. Its inspected revision notes show no
repeated budget increases. Its smaller verification surface does not justify
that same budget here; this plan separates code, configuration, and prose costs
and allows module splitting.

Read these supporting documents before implementation:

- [Architecture](../rust-multithreaded-logging-framework-for-python-design.md),
  especially §6.6 and producer/worker ownership.
- [Configuration design](../configuration-design.md), preserving existing
  configuration behaviour throughout 3.5.1.
- [Rust fixtures](../rust-testing-with-rstest-fixtures.md) and
  [Rust doctests](../rust-doctest-dry-guide.md).
- [PyO3 concurrency](../multithreading-in-pyo3.md), interpreted against the
  currently pinned PyO3 APIs rather than copying older API spellings.
- [Developer guide](../developers-guide.md), including finalizer subprocesses,
  feature lanes, documentation examples, and build prerequisites.
- [Documentation style](../documentation-style-guide.md) and `AGENTS.md`.

Use `codegraph-mcp` for relationships and `leta` for symbol navigation, falling
back to targeted reads if unavailable. Load `python-router` and `rust-router`;
route to Python types/APIs, errors/logging, Hypothesis, Rust FFI, and proptest
only as each facet requires. Use `execplans` to maintain this document,
`firecrawl-mcp` for upstream research, and `logisphere-experts` for design
review. Use `mapsplice` when marking the roadmap at completion. Gate execution
belongs to a scrutineer, sequentially for this candidate.

## Conformance basis

No separate terms of reference exist for this task. The governing revisions are
the baseline versions of roadmap §3.5.1, message-design sections Python call
contract, Caller-to-worker data flow, Bounds and failure model, and ADR
0012. The following identifiers summarize obligations rather than replacing
those documents:

- REQ-CALL: all existing Python entry points accept the specified message
  arguments and explicit style; stubs and runtime agree. EP-M2, evidence V2.
- REQ-GATE: style/context errors remain visible while disabled calls do no
  message work; exception selection precedes conversion. EP-M2, evidence V2.
- REQ-BYTES: independent 65,536-byte template/output budgets, charged UTF-8
  prefix/suffix, checked failure, unchanged failed reservations. EP-M1, V1/V3.
- REQ-FAIL: fixed sentinel, once-per-call counters, fatal propagation, and
  both caller-thread guards survive cleanup. EP-M2, V4.
- REQ-OWN: only final owned text reaches the existing producer; no new worker
  Python attachment or formatting; caller location remains correct. EP-M2/M3,
  V5. Exhaustive queue lifecycle verification remains 3.5.2.
- REQ-DOC: accurate guide, architecture, developer conventions, and done
  roadmap entry only after acceptance. EP-M3, V6.

Current gaps are unsupported arguments/non-string messages, absent budgets and
counters, and module source capture before acceptance. Each is addressed above.

## Proposed implementation

### Message materialization and call ordering

Introduce `rust_extension/src/message_interpolation/`, split into
orchestration, Python operations, accounting, and guard files. Compile the
parent and accounting modules under `cfg(any(feature = "python", test))`; gate
Python operations, orchestration, and guards with `feature = "python"`. Native
unit and behavioural tests therefore exercise the same accounting source
without exporting private helpers or suppressing dead-code warnings. The result
is a typed outcome containing owned text and success/truncated/failure
disposition, or a recursive-drop outcome; fatal Python errors remain `PyErr`.
Successful and contained-failure outcomes hold no template, argument,
traceback, or formatted error representation. A fatal `PyErr` returned only to
the caller may retain its original traceback; it never enters a record.

Adapt methods and module functions to borrow the message as a Python object and
the variadic tuple without eager extraction or copying. Validate selector and
existing context requirements before the level gate. A non-string selector
raises `TypeError`; a string other than `%` or `{` raises `ValueError`, even
when disabled. Validate selected `exc_info` after admission and before message
callbacks. Preserve its selected exception through later conversion failures.

After acceptance, a no-argument string or string subclass follows the legacy
literal path: use underlying contents, with no `__str__`, escape processing,
new cap, or conversion guard. All other paths use the conversion guard and
reject more than 32 positional arguments before visiting their elements.

For percent calls with arguments, normalize exactly one truthy
`collections.abc.Mapping` to the operand without enumerating/copying it;
otherwise keep the tuple, including a lone empty mapping. Normalize before
`str(message)`, then test the normalized operand's truthiness again before
percent interpolation. Exact strings bypass conversion; subclasses with
arguments use their `__str__`. Use Python's Unicode percent operation rather
than implementing a format parser. Non-string messages without arguments
convert once and receive only output truncation, not template admission.

For brace calls with arguments, exactly one mapping uses native
`str.format_map(mapping)`, including an empty mapping. Other calls use native
`str.format(*args)`. No fields come from `extra`, active context, or arbitrary
keywords. Preserve native conversions, format specifications, and escapes;
never retry another style on failure.

Both logger and module entry points call this same materializer. Retain their
existing metadata/capture adapters and converge on existing producer methods.
Do not make module functions call a public Python wrapper if doing so changes
source depth, return shape, or supported keywords. Update every Rust caller of
changed binding helpers atomically; no temporary compatibility façade.

### Byte accounting and Unicode extraction

Use `ByteCount` and independent `ByteBudget` instances with limits 65,536. The
documented starting dependency is `bytebudget = "0.0.1-rc.1"`; resolve and lock
a compatible release during EP-M1. Its accounting domain is `u64`. Use checked
conversions from host lengths and checked byte arithmetic.
`ByteBudget::try_reserve` returns `CapacityExceeded`; `release` returns
`OverRelease`; rejected operations leave state unchanged. `ByteCount` exposes
`new`, `get`, `checked_add`, and `checked_sub`. No invented generic counter
wrapper should duplicate this state.

Do not request full UTF-8 encoding of an oversized Python result. Read bounded
pieces using public PyO3/Python Unicode operations without subclass callbacks,
encode only bounded pieces, and inspect enough input to distinguish exact fit
from overflow. A small fixed chunk size is an implementation choice validated
against real Unicode objects. Process code points in deterministic order. An
unencodable code point (including a lone surrogate) encountered before overflow
yields the ordinary formatting-failure outcome. Once a valid scalar establishes
overflow, truncate and ignore the remaining tail. A chunk encoder must not let
an error later in that chunk override an earlier overflow: refine the chunk in
scalar order. Legacy direct strings retain existing extraction behaviour.
Template admission must finish before invoking either interpolation operator.
Stop on overflow rather than traversing the rest merely to calculate an exact
rejected size.

Reserve each complete scalar or bounded chunk before appending it. A chunk that
does not fit must be refined to its longest scalar-aligned fitting prefix, not
dropped wholesale. For an exactly fitting output retain all bytes and no
suffix. Once overflow is established, trim the retained prefix to the longest
prefix fitting alongside `...`; release the removed charge before reserving and
appending that three-byte suffix. The emitted byte length must equal the
recorded charge. Over-release is a defect, never a reset-and-continue path.
Checked-arithmetic failure takes the fixed failure outcome. Only output
capacity exhaustion truncates; template capacity exhaustion fails.

### Failure containment and re-entry

Ordinary `Exception` failures yield `<message formatting failed>` and increment
`message_format_errors` once, then pass normally through filters and dispatch.
`MemoryError` and exceptions outside `Exception` propagate with no record and
no formatting-error/truncation increment. Successful clipping increments
`message_truncations` once. Neither counter is a queue-drop counter.

Use caller-thread guards shared across logger instances, with automatic reset
on every exit. The conversion guard covers Python temporaries and exception
cleanup. Calls requiring conversion while either guard is active increment that
nested logger's error counter once and return `None` before record construction
or filters. An outer success remains successful. After an outer ordinary
failure leaves the conversion guard, hold a separate sentinel-dispatch guard
across its synchronous pipeline and cleanup, so a sentinel filter cannot
re-enter conversion. Direct no-argument strings/subclasses bypass both guards.

Release helper-owned message/template/argument references before dispatch;
retain the selected caller-owned exception reference until deferred capture
finishes, as the existing capture contract requires. Review declaration and
drop order explicitly: reference decrements can run finalizers and are part of
the guarded region. Do not stringify errors or emit recursive diagnostics. The
original Python frame may retain arguments until return. Native Python
operations can allocate huge intermediate strings or run arbitrary code; the
contract bounds retained text, not CPU, transient memory, or total record size.

## Verification plan

### Model, assumptions, and non-vacuity

Model output as a string prefix plus optional suffix and its actual
`ByteBudget` charge. Model accounting transitions as reserve/release with an
immutable limit and a reference integer balance. The boundary's observable
states are disabled, direct literal, conversion, ordinary failure, fatal
failure, truncation, and recursive drop. Both guards are caller-thread state,
not logger state.

AXIOM-PY is Python's documented Unicode operations and logging normalization,
verified at the repository boundary against real interpreter objects. It is not
a claim that user callbacks terminate or are pure. AXIOM-BUDGET is the crate's
checked arithmetic and transactional reservation/release contract. AXIOM-PYO3
is safe public Python-reference ownership and attachment semantics.
AXIOM-DISPATCH is the existing owned-record producer; regressions still run. No
new axiom assumes an obligation's conclusion.

The design explicitly assigns accounting to `bytebudget`; no local Verus, Kani,
or CrossHair milestone is needed. Property tests check repository-owned
integration, not a reimplementation or proof of third-party internals. If a new
local universal arithmetic lemma becomes necessary, stop and revise the plan
before adding it; any approved Verus milestone must name its executable proof
command and production bridge alongside ordinary gates.

### V1: accounting and prefix obligations

INV-BUDGET: charge never exceeds limit, rejected reservations do not mutate it,
and releases match charged bytes. L-PREFIX: output is the longest valid UTF-8
prefix allowed by the suffix policy, with actual byte length equal to charge.
Use rstest fixed boundaries and proptest generated reserve/release sequences
against an independent `u128` reference model in proposed
`rust_extension/src/message_interpolation/tests/accounting.rs` and
`properties.rs`. Exercise the production accumulator, not only the crate.

Generate empty, exact-fit, rejected, trim/release/suffix, repeated failure, and
balanced-release sequences. Include quantities near `u64::MAX` through pure
arithmetic inputs without allocating corresponding buffers. Cover checked
overflow and invalid release rejection explicitly. Require witness cases for
each transition and report generated-case classifications. Avoid filtering away
rejected operations. A temporary seeded defect that appends without reservation
or omits suffix charging must be rejected; restore it before gates. Fixed cases
include 65,535/65,536/65,537 bytes, 1–4-byte scalars, a multibyte scalar
crossing the suffix boundary, and a failed chunk followed by scalar refinement.
Acceptance is passing native tests with these witnesses, not merely a proptest
run that never reaches capacity.

### V2: call compatibility and gating

INV-CALL: valid argument-bearing percent calls agree with
`logging.LogRecord(...).getMessage()` under the supported interpreter. Use
fresh equivalent objects for oracle and implementation so side effects are not
shared between runs. Test tuples, numeric width/precision, `%s`, `%r`, percent
escapes, empty/truthy/custom mappings, and string subclasses. Separately assert
normalization before message conversion with an ordered event trace and a
mapping whose first truthiness call changes the message; cover the second
truthiness call too. No-argument literal behaviour is intentionally tested
against the design, not that oracle's subclass conversion.

INV-GATE: disabled and below-threshold calls invoke no message `__str__`,
`__repr__`, mapping recognition/truthiness/lookup, or `__format__`. Use raising
hooks and an event list, across every method/alias, `log`, exception wrapper,
and each module function. Assert invalid selectors, context, levels, and
unknown keywords still raise according to their existing contracts. Pin 32/33
argument admission before any element visit. Compare runtime signatures and
stub declarations, preserving each surface's own keyword set.

Add `tests/test_message_interpolation.py`, `tests/test_message_entrypoints.py`,
and small shared fixtures as needed. Cover non-string no-argument conversion,
literal `%`/`%%`/braces, explicit brace positional/mapping operations,
conversions and format specifications, and
omitted/explicit-falsy/explicit-tuple exception capture. A disabled raising
object and a successful numeric format are non-vacuity witnesses; removing the
gate or mapping normalization must fail their regressions.

### V3: generated Unicode boundary evidence

INV-TEXT: new successful output is valid UTF-8 of at most 65,536 bytes, exact
fits remain unchanged, and truncation uses the longest prefix plus `...`.
Oversized templates fail before argument conversion; oversized non-string
no-argument output truncates. Use Hypothesis in
`tests/test_message_interpolation_properties.py` with Unicode scalar strings,
separately generated surrogate cases, and lengths concentrated around both
limits. Place surrogates before, at, and after the first over-budget scalar;
assert the same outcome across chunk sizes, including scalar-at-a-time reads.
Cover percent, brace, and non-string paths. For valid scalar strings use a
simple Python oracle that encodes test text and computes the expected prefix;
production must not copy that full-encoding strategy. Surrogate cases use a
scalar-order oracle so an ignored tail surrogate does not incorrectly make the
test oracle fail. Assert exact bytes and both counter deltas, not just a length
inequality. Generate ASCII, two-, three-, and four-byte characters and record
class coverage. Explicit exact-fit/overflow examples prevent empty or
predominantly tiny data from yielding vacuous evidence.

### V4: failure and guard evidence

INV-FAIL: each ordinary failure emits only fixed sentinel text and increments
once; recursive attempts drop pre-filter; fatal errors propagate; guards reset.
Add `tests/test_message_interpolation_failures.py` and subprocess scenarios
under `tests/fixtures/`. Test lookup/truthiness/conversion errors, mismatched
formats, `MemoryError`, `KeyboardInterrupt`, `SystemExit`, and `GeneratorExit`.
After each path issue a normal call to prove reset. Re-enter through a second
logger and a sentinel-logging filter, covering outer success and failure,
reference finalizers, and no-argument subclass bypass. Assert the nested filter
never runs and nested counters change once. Use subprocess completion markers
after the re-entry call returns; timeout or missing marker fails. A temporarily
early guard reset must make the regression fail.

### V5: behavioural, snapshot, and end-to-end evidence

Use Rust rstest-bdd for real production accounting operations and pytest-bdd
for public calls. Add small `insta` snapshots of owned materialization output
and counters, and Syrupy snapshots of deterministic public rendered output,
including sentinel and truncation marker. Snapshot short injected-limit unit
cases rather than 64 KiB blobs. Never normalize away the marker, byte counts,
or counters. Assert boundary arithmetic directly in addition to snapshots.

Proposed `rust_extension/tests/features/message_accounting.feature`, bound by
`rust_extension/src/message_interpolation/tests/behaviour.rs` so private
production helpers need no public export, and
`tests/features/message_interpolation.feature`, bound by
`tests/steps/test_message_interpolation_steps.py`, include these acceptance
scenarios:

```gherkin
Feature: Bounded message accounting
  Scenario: A rejected reservation preserves the charge
    Given an output budget with 8 bytes charged out of 10
    When the accumulator attempts to reserve 3 bytes
    Then the reservation fails and 8 bytes remain charged

  Scenario: Truncation charges its suffix
    Given a materialized Unicode result exceeding the output limit
    When the accumulator retains a prefix and appends the truncation marker
    Then the retained text ends at a scalar boundary
    And its byte length equals the charge and does not exceed the limit
```

```gherkin
Feature: Python message interpolation
  Scenario: Percent arguments reach a real handler
    Given an enabled logger with a temporary file handler
    When the caller logs "user %s" with argument "Ada"
    And the handler is drained
    Then the emitted message is "user Ada"

  Scenario: Disabled calls do not convert arguments
    Given a logger below its configured threshold
    When the caller submits a message with a raising conversion hook
    Then the call returns None and the hook was not invoked

  Scenario: A failed conversion is contained
    Given an enabled logger with a temporary file handler
    When a message conversion raises an ordinary exception
    And the handler is drained
    Then the emitted message is "<message formatting failed>"
    And the formatting error counter increases once
```

Extend that Python feature with explicit brace mapping and overflowing Unicode
scenarios from V2/V3. Use deterministic handler drain rather than sleeps. Check
module caller pathname/line, a filter's final-message view, and one adapter
call retaining `args=()` to guard integration. A weak-reference and
mutation-after-return smoke test establishes ownership on accepted dispatch;
the complete lifecycle state machine remains 3.5.2. No wire-schema change is
planned, so run existing transport regressions without inventing a protocol.

### V6: documentation and cost evidence

Document only delivered behaviour in `docs/users-guide.md`, with percent,
brace, literal, error, and counter examples. Retain unsupported layout/config
statements until their own roadmap items land. Update architecture §6.6 and the
message design's implementation status selectively; ADR 0012 must not imply
that all its layout proposals shipped. Record new internal APIs in the message
design, and testing/dependency/conversion conventions in
`docs/developers-guide.md`. Record substantive deviations in an ADR linked from
the design; stop for approval before implementing a changed contract.

Add the narrowly scoped `scripts/measure_message_boundary.py` using
`pyperf.Runner.bench_func`, and its developer dependency `pyperf==2.10.0`. This
is a caller-only experiment, not the release benchmark laboratory. Use a
standalone `FemtoLogger("message-cost")` with propagation disabled and no
handlers (the enabled null case), with INFO for enabled and ERROR for disabled
INFO calls. Construct it outside timed functions. Before measurement assert
expected returned text, disabled `None`, and zero queue drops. After each
worker's run assert unchanged queue drops and, when available, zero formatting
errors/truncations. Fail on correctness mismatches or drops.

Measure named disabled-literal, enabled-literal, caller-preformatted-percent,
and caller-preformatted-brace cases on both revisions; the timed preformatted
functions must include their formatting operation. Probe argument capability
outside timing and record unsupported cases explicitly on the old revision. On
the new revision additionally measure disabled/enabled percent and brace
argument calls. Keep case names stable; do not compare unsupported cases or
claim a speedup over `TypeError`.

Capture the baseline before editing runtime code in phase EP-M1, using the
inspected baseline runtime and the same measurement script, Python executable,
release/debug build mode, host, and configuration as the final candidate. Record
`python -VV`, build flags, actual commit/tree IDs, and raw JSON paths. Run no
concurrent candidate gates during measurement. Use the following commands after
building each runtime and installing the locked development dependencies; the
script must accept pyperf's ordinary runner arguments:

```bash
uv run --locked python scripts/measure_message_boundary.py --rigorous -o /tmp/351-before.json
uv run --locked python scripts/measure_message_boundary.py --rigorous -o /tmp/351-after.json
uv run --locked python -m pyperf compare_to /tmp/351-before.json /tmp/351-after.json --table
```

The first and second commands run at their respective baseline/candidate
stages, not consecutively against one runtime. Preserve existing artefacts by
using fresh names on reruns. Record pyperf's significance verdict and any
instability warnings. Accept only stable results; significant regressions over
3% disabled or 5% enabled-literal require explicit review, using benchmark
design §11.1's t-test method. New argument cases establish separate baselines.
This experiment measures no queued throughput, latency percentiles, or memory;
those remain release evidence under 3.5.5. No performance claim may imply that
this narrower experiment satisfies them. Do not alter ownership semantics to
hide a regression.

## Plan of work

### EP-M1: test-first accounting phase of the integration milestone

After approval, record the baseline gates, current literal behaviour, and V6
baseline timing before modifying runtime code. Add `bytebudget`, required Rust
behavioural/snapshot test dependencies, and a small Python-independent
accounting component used by the future materializer. Create V1 failing tests
first, observe the intended failure, implement the accumulator, and rerun. Add
its rstest-bdd scenarios and compact snapshots. Resolve tool compatibility
against the pinned Rust/rstest versions rather than assuming the requested test
crates are already installed.

EP-M1 is a test-first phase, not a separately committable plateau. Run its
focused tests and record REQ-BYTES evidence, then proceed directly to EP-M2.
The first implementation milestone comprises EP-M1 and EP-M2 together: its
single atomic commit includes the accounting component and all consumers. Do
not add exports, fake callers, or suppressions to manufacture an earlier
commit. Before that commit, recovery means preserving the working diff and
removing only this task's uncommitted work when explicitly requested. Remaining
gaps are public integration, guards, and generated Python coverage.

### EP-M2: integrate all Python calls and failure policies together

Add V2/V4 red tests before changing bindings. Adapt every entry point, wrapper,
Rust caller, and stub together, plus counter initialization/accessors.
Implement native Python semantics, bounded extraction, guard lifetime, and
existing producer integration. Add V3 properties and fixed tests, then refactor
into small modules without changing behaviour. A strict pytest expected-failure
marker may record the initial red phase, but remove it for the final run. Do
not commit failing tests or leave expected failures hiding requirements.

The plateau accepts all specified calls with safe errors, counters, and no
message work when disabled. Run V1–V4 and all milestone gates. Check REQ-CALL,
REQ-GATE, REQ-BYTES, and REQ-FAIL and inspect the owned-record/drop boundary.
Recover by reverting the complete integration commit, including stubs and
wrapper; never revert only one language's signature. Remaining work is
behavioural output, focused end-to-end validation, cost evidence, and guides.

### EP-M3: demonstrate observable behaviour and close documentation

Complete V5/V6 without expanding into other roadmap items. Review deterministic
snapshots, run real handler/drain scenarios and ownership smoke tests, record
caller costs, and reconcile guide/design/developer documentation. Run every
milestone gate plus Markdown/Mermaid gates and the production API boundary
check when test-only hooks change. No test helper may leak into the shipped
Python API. Review conformance and remaining 3.5.2 handoff explicitly.

Only when all 3.5.1 evidence passes, use `mapsplice` to mark its checkbox done
in `docs/roadmap.md`; leave every neighbouring item untouched. Commit the
validated completion changes. The plateau is a delivered 3.5.1 feature with
honest documentation and rollback commits. Recover via a normal revert of the
completion commit and reopen the roadmap checkbox if acceptance is withdrawn.

## Concrete steps and validation

Run commands from the repository root. Preserve the configured compiler
wrappers and shared Cargo cache; never put build output under `/tmp`. Use
`/tmp` only for evidence logs. Validate the actual candidate sequentially:

```bash
set -e -o pipefail
make fmt 2>&1 | tee /tmp/femtologging-351-fmt.out
make check-fmt 2>&1 | tee /tmp/femtologging-351-check-fmt.out
make lint 2>&1 | tee /tmp/femtologging-351-lint.out
make typecheck 2>&1 | tee /tmp/femtologging-351-typecheck.out
make test 2>&1 | tee /tmp/femtologging-351-test.out
make markdownlint 2>&1 | tee /tmp/femtologging-351-markdownlint.out
make nixie 2>&1 | tee /tmp/femtologging-351-nixie.out
```

Run each command only after its predecessor exits successfully. Record the
candidate commit/tree and log paths per milestone, preserving earlier logs with
milestone suffixes. Queue waits are not failures or passes. A test timeout or
missing terminal result is incomplete evidence, not permission to commit. Read
a failed gate's log and fix its cause before rerunning. If generated
`typos.toml` changes independently, follow `AGENTS.md`'s separate-base policy.

After `make build`, these focused commands identify the proposed suites; run
them with the same logging discipline and no concurrent candidate gate:

```bash
cargo test --manifest-path rust_extension/Cargo.toml --no-default-features message_interpolation
cargo test --manifest-path rust_extension/Cargo.toml --no-default-features --features python message_interpolation
UV_CONFIG_FILE="$PWD/.github/uv-test-util.toml" uv run --locked pytest -q tests/test_message_interpolation.py
UV_CONFIG_FILE="$PWD/.github/uv-test-util.toml" uv run --locked pytest -q tests/test_message_entrypoints.py
UV_CONFIG_FILE="$PWD/.github/uv-test-util.toml" uv run --locked pytest -q tests/test_message_interpolation_properties.py
UV_CONFIG_FILE="$PWD/.github/uv-test-util.toml" uv run --locked pytest -q tests/test_message_interpolation_failures.py
UV_CONFIG_FILE="$PWD/.github/uv-test-util.toml" uv run --locked pytest -q tests/steps/test_message_interpolation_steps.py
```

Acceptance requires non-zero intended test counts, all cases passing, reviewed
snapshots, generated boundary classes exercised, and the recorded negative
controls failing for the intended reason. Rename commands with test files if
splitting changes their names. The planning-only PR runs `make fmt`,
`make check-fmt`, `make markdownlint`, and `make nixie`; implementation
milestones require the full sequence above, including the requested lint and
test gates.

## Tolerances (exception triggers)

**Authorized budget exception (2026-12-07).** Against the live target
`7161008a247d9d67115cf1cd376de401d5c2cf32`, excluding ExecPlans, the candidate
changes 57 code files with 6,936 lines of code churn. The maintainer authorized
a budget exception raising the line ceiling from 3,500 to 7,000; the measured
churn is within that ceiling. The 40-file guideline is also exceeded (57), and
the same authorization accepts the measured overrun. Configuration (851 lines
of 900) is within budget. Documentation is 276 lines of 500, but 9 files
against the 6-file guideline. This documentation file-count overrun is also
covered by the maintainer's authorized exception: the extra files are the
README status and the 0.2.0 migration-guide section the formal review required,
the lines remain within their budget, and no unrelated documentation was added.
Earlier measurements during the review rounds rose from 49 files/5,557 lines
through 54 files/6,880 lines to this figure as repair rounds added their own
witnesses; a comparison taken against the plan's original `f77b4c2b` baseline
instead of the live target would inflate every figure with the target's own
commits and must not be attributed to this PR.

**Spend.** Production sources account for 2,185 lines, below the survey's
~2,800 production projection. The other 4,751 lines are tests, fixtures,
feature files, snapshots, and the benchmark script. The spend is in-scope
evidence: the plan's V1–V5 matrix plus the witnesses the hosted completeness
assessment required (mapping-truthiness order, a non-string boundary, a
surrogate exactly at the output boundary, generated reserve/release and
release-path sequences, a nested 33-argument call, a subprocess sentinel
filter, queued-handler ownership, generated class coverage, and UTF-8 width
coverage). No unrelated refactor, dependency, or public API was added.

**Reducing duplication, NIH, and unnecessary code.** The evidence was
consolidated rather than repeated: the percent and brace boundary properties
are one parametrized case sharing a single contract assertion; the accounting
classifier lives in small single-purpose helpers with a table-driven fixed
witness, and its generated coverage is one module; the Python width evidence is
one self-contained generated test after two earlier forms were removed. The
implementation reuses upstream and standard-library behaviour instead of
reinventing it: `bytebudget` supplies transactional accounting (no second
arithmetic kernel), CPython's `%` and `str.format` plus
`logging.LogRecord.getMessage` are the differential oracles, and PyO3's
`PyStringMethods::code_point_len` and the base `str.__getitem__` replace custom
Unicode handling. An attempted aggregate generated-count harness was removed
because it could not prove coverage; the fixed table plus deterministic
generated coverage replaced it. No proof machinery, logging framework, or
unrelated refactor was added, and modules were trimmed to stay within the
400-line cap.

Compare implementation changes to the live target
`7161008a247d9d67115cf1cd376de401d5c2cf32`, excluding every ExecPlan from all
counts. Use `git diff --numstat BASE -- . ':!docs/execplans/**'` and
`git diff --name-only BASE -- . ':!docs/execplans/**'`, substituting that SHA.
The original planning baseline `f77b4c2bc3ef947f0c7fccaac5211ca521582bb7` is
historical context only; measuring against it inflates every figure with the
commits the target has since absorbed. Count additions plus deletions (churn),
including staged/unstaged work and new files after staging them for review.
Classify whole files once: source, tests, features, snapshots, and executable
scripts are code; manifests, lockfiles, and declarative settings are
configuration; remaining guides/design prose are documentation. Generated
lockfiles and snapshots are not excluded.

The surveyed implementation allows 40 code files/3,500 lines of code churn
(about 2,800 expected plus 700 contingency for fixtures and file splitting), 4
configuration files/900 lines (about 600 plus 300 for resolved test tools), and
6 documentation files/500 lines (about 350 plus 150 for conventions). The
authorized exception above raises the code line ceiling to 7,000; the file
guideline and the other category budgets are unchanged. Enforce each category
independently. ExecPlans use none of these budgets. These limits cover
substantial tests, not permission for unrelated refactors.

Stop, record the issue and options, set status BLOCKED, and await explicit
approval if a size limit is exceeded, another dependency/public API is needed,
unsafe Unicode access appears necessary, the bytebudget API cannot meet the
contract, a guard requires changing worker ownership, or the same failure
survives five focused fixes. There is no wall-clock limit. Do not weaken a
contract, property generator, or gate to stay inside a tolerance.

## Risks

- High impact, medium likelihood: Unicode conversion accidentally creates a
  second full encoded buffer. Mitigate with bounded public string operations,
  oversized-result tests, and source review of every extraction call.
- High impact, medium likelihood: Python decrements run finalizers after a
  guard reset or under a lock. Mitigate with explicit drop scopes and bounded
  subprocess re-entry witnesses.
- High impact, medium likelihood: mapping/subclass normalization changes
  callback order. Mitigate with fresh-object differential tests and event logs.
- Medium impact, medium likelihood: new Rust test dependencies conflict with
  pinned rstest/toolchain. Resolve in EP-M1; escalate incompatibility rather
  than upgrading unrelated dependencies silently.
- Medium impact, medium likelihood: literal-call overhead regresses. Preserve
  the direct path and measure before considering optimization or deferral.
- Medium impact, low likelihood: new stub signatures overpromise exception or
  module keywords. Inventory and test each surface's own binding contract.

## Progress

- [x] (2026-11-30) Inspected contract, entry points, dependencies, and gates.
- [x] (2026-11-30) Completed two Wyvern reconnaissance workstreams.
- [x] (2026-11-30) Drafted approval-gated implementation and verification plan.
- [x] (2026-11-30) Applied all six expert perspectives and reconciled findings.
- [x] (2026-11-30) Passed planning-only documentation gates.
- [x] (2026-11-30) Published the planning-only draft PR (#719) and obtained
  explicit implementation approval.
- [x] (2026-11-30) EP-M1: accounting boundary and Rust evidence. The
  `message_interpolation` module adds checked template/output budgets over
  `bytebudget`, a bounded output accumulator, native unit tests, a proptest
  reference model, and rstest-bdd accounting scenarios. 34 focused tests pass
  in the `--no-default-features` native lane and the `--features python` lane.
- [x] (2026-11-30) EP-M2: Python integration and failure invariants. Every
  logger method, the exception wrapper, module-level functions, stubs, and
  `_compat.py` accept positional arguments and `message_style`. Percent and
  brace interpolation use Python's own operators, the conversion and sentinel
  guards are thread-local, and the format-error and truncation counters are
  exposed. Python unit, entry-point, failure, Hypothesis, and pytest-bdd suites
  pass, and the full pytest suite reports 2579 passed, 17 skipped.
- [x] (2026-12-01) EP-M3: observable acceptance, documentation, and roadmap
  completion. `insta` snapshots of retained text, charge, and disposition;
  Syrupy snapshots of the public rendered sentinel, truncation tail, and
  counters; a weak-reference and mutation-after-return ownership smoke test;
  users-guide, architecture, message-design, ADR-status, and developer-guide
  updates; and the roadmap checkbox.
- [x] (2026-12-01) Final acceptance evidence on candidate `a57ab9cd`: every
  deterministic gate passed. Logs are under `/tmp/femtologging-351-g4-*`: `fmt`
  (11s), `check-fmt` (3s), `lint` (4812s), `typecheck` (249s),
  `check-build-tools`, `build` (43s), `makeutil`, `lint-rust-clippy` (698s),
  `loom-runner-test` (3s), `cargo fetch`, `cargo fmt --check`, and the four
  cargo test lanes: `none` (6615s), `python` (5007s), `log-compat` (3859s),
  `tracing-compat` (3582s). pytest reported 2593 passed, 17 skipped, and 74
  snapshots passed. `markdownlint` and `nixie` passed. The known free-threaded
  GIL-release flake did not occur.
- [x] (2026-12-01) Rebased onto `main` at `63f62329` once the base had moved
  four commits ahead (a `scopeguard` dependency and a Rust 1.100.1 toolchain
  bump). The replay was audited with `range-diff` and a diff comparison; only
  the target's own dependency change differs. The ambient Weave merge driver
  was disabled for the replay.
- [x] (2026-12-01) CodeScene remediation on the rebased candidate. The
  boundary now passes a `MessageCall`/`OwnedMessage` value instead of long
  argument lists, the four module-level wrappers are generated by one macro,
  and the manager flush test's record call moved into a helper. The PyO3
  bindings keep their parameters because those are the public Python signature,
  with the repository's existing directive recording that reason. `cs delta`
  against the target reports no new or degraded issue.
- [x] (2026-12-01) Module caller-location defect found and fixed. CPython gives
  C functions no frame object, so the module functions' depth-1 capture skipped
  to the caller's caller; depth 0 is correct and the captured metadata is now
  carried into the record instead of discarded. An adapter-based test asserts
  the reported pathname and line number are the user's call site.
- [x] (2026-12-01) Hosted completeness assessment repair round. CodeRabbit's
  substantive assessment against `c0810877` reported five correctness defects
  and several evidence gaps; each was verified against the source and fixed.
  Percent calls now normalize the operand before converting the message and
  test it again before `%`; a non-string message with no arguments is converted
  once and clipped rather than treated as a template; template admission scans
  bounded chunks and stops at overflow; interpolation results and templates are
  coerced to an exact `str` so subclass indexing cannot run; and the
  argument-count failure now respects the caller-thread guards. New evidence
  covers the mapping-truthiness order, the non-string boundary, a surrogate
  exactly at the output boundary, generated reserve/release sequences against a
  `u128` model with over-release rejection, a nested 33-argument call, a
  sentinel-logging filter in a subprocess, queued-handler ownership, and a
  drained-file BDD assertion. A seeded append-without-reserve defect was
  rejected by the budget tests and then restored. The benchmark script now
  probes argument support and records unsupported cases instead of failing.
- [x] (2026-12-01) Rebased again onto `main` at `161cf139`, which adopted
  `unsafe_code = "forbid"` and the panic-style Clippy baseline (no
  unwrap/expect, indexing or string slicing, integer division, endian
  conversions, direct printing, `unreachable!`, `use_self`, or
  `str_to_string`). The message boundary needed no behavioural change: the two
  direct string slices became checked `str::get` prefixes, and three by-value
  parameters became borrows or `&str` so the new `needless_pass_by_value` rule
  holds. The rebase's one conflict was additive in the documentation-example
  feature file and both scenario outlines were kept.
- [x] (2026-12-02) Fourth assessment repair round. CodeRabbit found no
  further production correctness defect. A test-oracle bounds bug was fixed:
  the scalar-order oracle indexed `kept` when the cut equalled its length, so a
  multibyte overflow followed by a surrogate raised `IndexError`; the case is
  now a fixed witness asserting the retained prefix, marker, and counter
  deltas. The accounting behavioural scenarios now run in the native lane
  (three scenarios pass without the `python` feature), and a generated
  multibyte property pads a non-string rendering with two-, three-, and
  four-byte scalars to reach the output limit.
- [x] (2026-12-01) Third assessment repair round. A `str` subclass's
  `__len__` could reach the boundary through `PyAnyMethods::len`; code-point
  length now uses `PyStringMethods::code_point_len`, which reads the storage.
  Regressions use a subclass that lies about its length (an oversized template
  conversion must still fail admission and count once) and one whose length
  raises (the text must still be read). The native lane now runs the accounting
  properties; the Python chunk-size witness moved to its own gated module. A
  transition-classification test names accepted, rejected, trim-and-suffix, and
  over-release witnesses. A scalar-order oracle compares production with
  surrogates at six boundary-relative positions. The ownership weak-reference
  check now runs while the handler is blocked, with release in `finally`. Three
  seeded defects — a removed level gate, normalization moved after conversion,
  and an early guard reset — were each confirmed to fail their discriminating
  suites and then restored.
- [x] (2026-12-01) Second assessment repair round. CodeRabbit's re-assessment
  of `48502644` confirmed the five earlier repairs and raised two further
  defects, both verified and fixed: the converted template is kept for the `%`
  operator so a `str` subclass's `__mod__` override still runs, with reads
  performed through the base type's `__getitem__` so no subclass callback runs
  and no whole-string copy is made; and a fatal error from chunk encoding
  (notably a failed UTF-8 cache allocation) now propagates instead of being
  contained. Added evidence: a differential subclass-`__mod__` regression, a
  fatal-classification witness set, near-`u64::MAX` and checked-overflow
  accounting witnesses, a chunk-size-independence witness for template
  admission, a conversion-temporary finalizer subprocess scenario, and a queued
  ownership test that blocks the handler while the argument is mutated and
  released. The benchmark now distinguishes a disabled `None` result from empty
  text. The roadmap checkbox was reopened, since acceptance is not established
  while the plan is blocked.
- [x] (2026-12-02) Fifth assessment repair round. CodeRabbit again found no
  production correctness defect. The multibyte-plus-surrogate witness now also
  asserts that the scalar-order oracle itself returns the exact expected
  prefix, so the corrected bounds check is exercised; the rejection scenario
  now asserts the `CapacityExceeded` result instead of discarding it; and a
  fixed width-coverage witness builds a payload from one-, two-, three-, and
  four-byte scalars and asserts both counter deltas at the boundary. The
  generated non-string property now also asserts the formatting-error delta.
  The chunk-size requirement remains recorded as satisfied by scalar-at-a-time
  substitute evidence, pending the maintainer's acceptance.
- [x] (2026-12-02) Sixth to eighth assessment repair rounds. CodeRabbit's
  later assessments found no production correctness defect. Two earlier edits
  had silently missed their targets after formatting — the multibyte witness's
  oracle call and the non-string property's formatting-error delta — and both
  are now present and verified by grep before the push. The lone-surrogate
  property builds its payload from the generated prefix in both branches, so
  generated text contributes to the failure and truncation cases. A
  generated-sequence classification table names every family the plan
  enumerates — empty, exact fit, rejected, partial charge, repeated rejection,
  and balanced release — as a fixed reserve/release sequence; the
  repeated-rejection case asserts both refusals and the unchanged charge after
  each attempt. The percent and brace boundary properties now assert the
  formatting-error delta alongside the truncation delta. The churn was
  re-measured at 53 code files and 6,397 lines.
- [x] (2026-12-02) Rebased onto the live target `0d5ea37e` (PR #740). The
  replayed series is identical:
  `git range-diff 161cf139..69749d86 0d5ea37e..ccefbc26` reports all 24 commits
  unchanged, `git diff --check` is clean, and the tree differs from the
  pre-rebase head only by the target's own commit. The churn against the new
  target is 53 code files and 6,413 lines.
- [x] (2026-12-02) Ninth and tenth assessment repair rounds. CodeRabbit's
  re-assessment of `0fab4b76` found no production defect and confirmed the
  repeated-rejection and formatting-error deltas, but left two evidence gaps.
  The generated lone-surrogate property now compares its truncation branch with
  the scalar-order oracle exactly and asserts both counter deltas in both
  branches. A fixed-seed proptest run
  (`generated_sequences_exercise_every_class`) collects the class each
  generated reserve/release case reaches and asserts the union covers all six;
  the deterministic RNG makes the coverage claim reproducible and no per-class
  counts are recorded. CodeScene's hosted delta had failed on the earlier head
  with Bumpy Road Ahead and Large Method on the classification test and
  duplication in the boundary properties; the machinery moved to module scope,
  the test is now a table loop, and the two properties are one parametrized
  case with a shared assertion. Local `cs delta` reports no new findings, and
  the churn was re-measured at 53 code files and 6,530 lines.
- [x] (2026-12-02) Eleventh assessment repair round. CodeRabbit found that the
  classifier could claim classes the generated sequence did not reach: one
  refusal with retained charge was reported as repeated, and a balanced release
  stayed set after a later reservation. Classification now uses the refusal
  count, a reservation clears the balance flag, and the fixed table gains the
  two counterexamples. Generated coverage moved to its own module and now
  includes the trim/release/suffix class through a generated run over complete
  and truncated accumulator output, plus a generated run that records which
  UTF-8 scalar widths it exercises and asserts all four. The churn was
  re-measured at 54 code files and 6,614 lines.
- [x] (2026-12-03) Twelfth assessment repair round. CodeRabbit observed that
  truncation alone does not prove the release path ran, since an oversized
  first chunk truncates with nothing to release. The generated accumulator
  coverage now detects cases whose truncation begins while the retained charge
  exceeds the content capacity, asserts the marker suffix and a final charge
  equal to the emitted length, and requires at least one such case. The width
  evidence now records what the Python Hypothesis run exercises: the Unicode
  module's derandomized generated text records its UTF-8 widths and a following
  assertion requires all four, rather than treating the Rust run as a
  substitute. The status line was corrected to say the current assessment finds
  no outstanding defect and that earlier rounds did find production defects.
  The churn was re-measured at 54 code files and 6,660 lines.
- [x] (2026-12-07) Formal review remediation. CodeRabbit's first ready-PR
  review requested changes, all applied: the 32-argument tests now interpolate
  distinct plain values in both styles, the 33-argument witness records that no
  conversion ran, the empty-mapping case asserts the sentinel and error count,
  the `UserString` test is renamed to match its path, the queued-ownership test
  blocks on an earlier record and proves release while the target waits, the
  BDD step compares the complete formatted line, and the support module's
  file-wide Ruff suppression became one inline exemption. Documentation was
  corrected for recursion limits, chunking versus output precedence, the live
  churn baseline, the implemented BDD module, the logger module list, the
  measurement command, the 0.2.0 migration guide, and the README status. The
  Rust side gained a trybuild signature fixture, a const-context pin for
  `failure_sentinel`, an unused `py` parameter removed from `read_bounded`, and
  explicit rejection of message arguments and capture options in the non-Python
  build with tests for each case. The fixture's first form described
  `FemtoLogger.log` without its positional `level` and used a stand-in type;
  the incremental review caught that, and the fixture now mirrors the
  level-first signature and pins `FemtoLogger::py_log` through an exact Rust
  function pointer, with an in-crate test repeating the pin. The churn was
  re-measured at 57 code files and 6,936 lines, within the authorized
  7,000-line ceiling. The same follow-up found the README advertising message
  features absent from the published 0.2.0b1; it now states they arrive in the
  next release. The documentation file-count overrun (9 files against the
  6-file guideline) is recorded as covered by the same authorized exception,
  because the review required the extra files.
- [x] (2026-12-07) Maintainer decisions recorded. The maintainer authorized a
  budget exception raising the code line ceiling from 3,500 to 7,000 (the
  measured 6,936 lines are within it), accepted the scalar-order oracle as
  substitute chunk evidence (D6), and accepted the indicative cost comparison
  (D7). The plan moves from BLOCKED to APPROVED. The branch was rebased onto
  the live target `7161008a` (main had advanced through PRs #720, #739, #755,
  #758, and #759); `git range-diff 0d5ea37e..82fc67aa 7161008a..2323847f`
  reports all 36 commits unchanged and `git diff --check` is clean. The churn
  against the new target is unchanged at 54 code files and 6,672 lines.
- [x] (2026-12-03) Thirteenth assessment repair round. CodeRabbit observed that
  the width recording generated short strings without passing them through the
  boundary, and that its assertion depended on a preceding test's module
  global, so it failed when run alone or in a separate worker. Each generated
  case now draws a permutation of one representative scalar per UTF-8 width
  plus generated padding, renders it through the message boundary, and requires
  the rendered text to contain all four widths. The claim holds for every
  generated case, within the same test and process, and is checked against the
  boundary output rather than the input. The churn was re-measured at 54 code
  files and 6,672 lines.
- [x] (2026-12-02) Pre-change comparison reconstructed. The plan required the
  baseline before editing, which did not happen; the baseline runtime is
  nevertheless reproducible from git history, so `f77b4c2b` was built in a
  separate worktree and measured with the same script and interpreter. The
  baseline correctly reports all four argument cases as unsupported. pyperf
  `compare_to` on the four comparable cases reports disabled-literal 3.25 us ->
  4.70 us (1.45x slower), enabled-literal 10.8 us -> 8.99 us (1.20x faster),
  caller-preformatted-percent 7.91 us -> 11.7 us (1.48x slower), and
  caller-preformatted-brace 7.48 us -> 10.4 us (1.39x slower), geometric mean
  1.25x slower. Both samples carried stability warnings and pyperf reported no
  significance verdict, so these are indicative only. The apparent
  disabled-path slowdown is plausible: the boundary now validates
  `message_style` and retrieves context on every call, including rejected ones,
  as the call contract requires. Per the plan, a disabled-path regression needs
  explicit review; this is recorded for the maintainer rather than waived.
- [x] (2026-12-01) Candidate cost measurement recorded at
  `/tmp/351-after-final.json` (log `/tmp/femtologging-351-pyperf-final.out`).
  The pre-change baseline could not be captured and pyperf flagged the sample
  as unstable under host load, so the numbers are an indicative candidate
  baseline only, not a regression verdict. `disabled-percent` (4.28 µs) and
  `disabled-brace` (5.13 µs) track `disabled-literal` (4.19 µs), which is the
  evidence that a rejected call performs no message work.

## Surprises & discoveries

- The shipped Clippy lanes deny warnings with a `too_many_arguments` threshold
  of eight, but the test lane relaxes that lint. The Python `log` binding takes
  nine arguments, so only the production lane caught it; a scoped `#[expect]`
  records why the signature must stay.
- Ruff's forward-annotation analysis cannot parse a module-level
  `Literal = typ.Literal` alias used inside a `.pyi` annotation, reporting a
  syntax error even though the annotation is valid. Inline `typ.Literal[...]`
  is accepted.
- `mapsplice` cannot parse this roadmap: it fails on the unmodified target with
  `unsupported inline node linkReference`, so the checkbox was edited directly.
- The free-threaded development interpreter makes
  `test_file_handler_gil_release.py::test_operations_during_close_observe_a_closed_handler[handle-rotating]`
  fail intermittently (1 of 3 reruns) in a file this change does not touch.
- Formatting the percent case with `%` is intentionally kept in the cost
  script, because that formatting is the caller-side work being measured; an
  f-string would change what is timed.
- Module functions capture caller location before acceptance today; the new
  contract requires moving this work without shifting reported call sites.
- CodeGraph was unavailable to reconnaissance agents; targeted source reads
  and Leta supplied concrete evidence. Context packs exchanged source excerpts.
- Rust behavioural and snapshot tools requested here are new dev dependencies;
  Python equivalents and property tools already exist.
- Upstream `bytebudget` supplies transactional accounting, not Python Unicode
  extraction, truncation, or a CPU/transient-allocation sandbox.

## Decision log

- D1 (2026-11-30): Follow the existing design's bytebudget integration testing
  strategy, with no duplicate arithmetic kernel or new formal proof. V1/V3
  expose the repository-owned prefix/admission obligations directly.
- D2 (2026-11-30): Keep one shared materializer and existing producer adapters.
  This preserves metadata/capture semantics without adding worker machinery.
- D3 (2026-11-30): Keep comprehensive lifecycle verification in 3.5.2 while
  requiring guard, ownership, and real-output smoke evidence in 3.5.1.
- D5 (2026-12-01, accepted 2026-12-07): Record the size-tolerance breach and
  stop for explicit approval rather than waiving it. The extra churn is
  in-scope test evidence demanded by the plan and the hosted assessment;
  production code stayed near the survey. The maintainer authorized the overrun
  with a budget exception raising the code line ceiling to 7,000; the measured
  6,672 lines are within it (Tolerances).
- D4 (2026-11-30): New bounded paths treat Unicode encoding failures as ordinary
  formatting failures; legacy literal extraction keeps its existing behaviour.
  The proposed message design records deterministic scalar-order precedence: an
  encountered encoding failure before overflow fails; an unvisited tail after
  overflow is ignored, independently of chunk size.
- D6 (2026-12-02, accepted 2026-12-07): Offer the scalar-order oracle as the
  substitute evidence for the plan's cross-chunk-size comparison. Production
  reads output one scalar at a time, and adding a chunked production reader
  solely to satisfy the test would add unreachable code. The maintainer
  accepted the substitution.
- D7 (2026-12-02, accepted 2026-12-07): Record the reconstructed before/after
  cost comparison as indicative, not a regression verdict: both samples carried
  stability warnings and pyperf reported no significance result. The maintainer
  accepted the indicative comparison, including the apparent disabled-path
  difference, in place of further measurement; it is not treated as a confirmed
  regression.

## Outcomes & retrospective

Delivered. Roadmap task 3.5.1 is implemented, documented, and gated on
`82fc67aa` (replayed identically onto the live target as `2323847f`): every
deterministic gate passed sequentially (cargo lanes at 1724/1724/1724/1845
passed; trybuild 27/27 and 28/28; pytest 2703 passed, 17 skipped, 78
snapshots), hosted CI and CodeScene are green, and the roadmap checkbox is
checked. The user guide, architecture, message design, ADR status, and
developer guide describe the shipped behaviour; brace record layouts,
configuration wiring, and network-handler restrictions remain proposals for
3.5.3–3.5.9.

Post-acceptance review found further issues, all fixed: CodeScene reported
argument-count and duplication findings on the new code, cleared by refactoring
rather than suppression outside the binding signatures; the module-level
caller-location capture was off by one frame, now corrected and covered by a
regression test; and three hosted-assessment rounds produced eight correctness
defects (normalization order, the non-string no-argument path, unbounded
template admission, subclass callbacks during extraction, the argument-count
guard path, subclass `__mod__` dispatch, swallowed fatal errors, and a
subclass-dispatched length read), each repaired with a discriminating
regression. Later rounds added the generated release-path, class-coverage, and
UTF-8 width witnesses and corrected the classifier's class boundaries. The
roadmap checkbox was reopened while the plan was blocked; the maintainer
accepted the recorded decisions on 2026-12-07 and the checkbox is checked again.

Deviations recorded rather than silently absorbed: the pre-change pyperf
baseline was not captured before implementation began; it was later
reconstructed from git history, and the resulting comparison is recorded as
indicative under D7 rather than as a regression verdict. `make test` exceeded
the harness cap under a saturated compile pool and was run as its twelve exact
constituent commands instead; `mapsplice` could not parse the roadmap and the
checkbox was edited directly; and one free-threaded GIL-release test flaked
once in three reruns in an untouched file, then passed on the final gate run.

Historical EP-M1/EP-M2 milestone record (2026-11-30), retained for the decision
trail; the final evidence and status are recorded above. EP-M1 and EP-M2
delivered the bounded caller-side materializer. The `message_interpolation`
module splits into `accounting` (native checked budgets), `python` (Python
operations), `guards` (caller-thread re-entry), and `materialize`
(orchestration and failure policy), with the producer glue in
`logger/producer/boundary.rs`. Percent and brace calls run Python's own
operators; a lone truthy mapping is the percent operand, brace positional
arguments spread into `str.format`, and no-argument strings stay literal. The
first drafts of the accumulator trimmed only the incoming chunk rather than the
retained text, which proptest caught as a prefix violation; the fix releases
the retained tail before charging the marker and discards the chunk once the
retained text already fills the content budget.

Verification so far: 34 focused Rust tests across the native and python lanes;
Python suites for interpolation (40), entry points (15), failures (11), and
properties (5), plus 5 pytest-bdd scenarios; the full pytest run reports 2579
passed and 17 skipped with no regressions. Remaining for EP-M3: insta/Syrupy
snapshots, the ownership mutation/weak-reference smoke test, the pyperf cost
experiment, documentation updates, and the roadmap checkbox. Expert review
resolved Unicode precedence, native-test feature gating, fatal-exception
ownership, deferred capture lifetime, the first atomic commit boundary, and
executable baseline measurement. Planning-only `make fmt`, `make check-fmt`,
`make markdownlint` (including spelling), and `make nixie` passed on
2026-11-30. Logs are `/tmp/femtologging-351-plan-<gate>.out`; no spelling
configuration drift occurred. Code lint/typecheck/test gates have not been run
for this documentation-only change and remain mandatory during implementation.
Publication is the remaining delivery step; implementation approval remains a
separate explicit decision.

## Upstream research and artefacts

Firecrawl research on 2026-11-30 confirmed the [ByteCount API][byte-count],
[ByteBudget API][byte-budget], and
[CPython logging implementation](https://github.com/python/cpython/blob/3.14/Lib/logging/__init__.py).
The stdlib oracle normalizes a single truthy mapping before `getMessage()`
converts the message and tests arguments again. Use the installed interpreter's
stdlib during differential tests; the linked source establishes intent.

The
[rstest-bdd runtime documentation](https://docs.rs/rstest-bdd/0.5.0/rstest_bdd/)
distinguishes the runtime registry from procedural macro support. Verify the
chosen matched runtime/macros versions and fixture compatibility in EP-M1; do
not copy generated research examples without checking actual exports.

Planning context packs: `pk_csulsgh4` (normative contract), `pk_ticr4rvg`
(Python surfaces), and `pk_hjs6m5ki` (Rust boundary). These are review aids;
this plan contains the durable instructions and does not require those packs.

Revision note (2026-11-30): Initial draft records the bounded implementation,
verification witnesses, scope exclusions, and explicit approval boundary.

Revision note (2026-11-30, expert review): Telefono's Unicode ambiguity is
resolved with scalar-order precedence and chunk-independent witnesses.
Doggylump's fatal-exception and deferred-capture lifetime clarifications are
explicit. Pandalump and Dinolump's feature-gating and milestone concerns now
lead to native accounting tests and one atomic EP-M1/EP-M2 commit. Buzzy Bee's
cost concern adds a bounded pyperf script, baseline timing, and executable
comparison commands. Wafflecat's bounded-tail alternative preserves the
retained-data contract without a full-result scan. No runtime work is approved.

[byte-count]: https://docs.rs/bytebudget/0.0.1-rc.1/bytebudget/struct.ByteCount.html
[byte-budget]: https://docs.rs/bytebudget/0.0.1-rc.1/bytebudget/struct.ByteBudget.html
