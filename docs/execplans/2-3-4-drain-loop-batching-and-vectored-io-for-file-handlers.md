# 2.3.4. Implement file and stream worker batching

Status: BLOCKED at EP-M4 — EP-M1 to EP-M3 implemented and pushed. Two decisions
are outstanding: the file throughput acceptance and a code-budget overrun (see
Outcomes). Approval was recorded on 2026-11-30 at
`fde6952c21e4d07366b1bc15b09cdce72b530642`.

Branch: `2-3-4-drain-loop-batching-and-vectored-io-for-file-handlers`.

This execution plan is a living document. Constraints, tolerances, risks,
progress, discoveries, decisions, conformance, verification, and outcomes must
remain current at each milestone.

## Purpose / big picture

Femtologging moves logging work onto consumer threads. Under sustained load,
those threads currently write individual lines even when several records are
ready. This work groups immediately available records and submits their bytes
through vectored I/O: one writer operation accepts several byte slices. For
example, logging `first` and `second`, then flushing, must still produce exactly
`first\nsecond\n` with a message-only formatter, in that order. A successful
explicit flush remains an ordered writer-flush acknowledgement, not a promise
of durable storage or successful delivery of every earlier record.

Completion requires measured throughput improvements for both file and stream
workers against capacity-one baselines, alongside unchanged output and
lifecycle contracts. No time-based waiting is introduced to fill a batch. HTTP,
sockets, logger dispatch batching, queue overflow redesign, new Python
configuration knobs, and broader benchmark-roadmap work are excluded.

## Context and orientation

The inspected base is `f77b4c2bc3ef947f0c7fccaac5211ca521582bb7`. Paths below
are relative to the repository root. Recheck them after any rebase.

`rust_extension/src/handlers/file/worker.rs` already defines `BatchConfig`,
`WorkerConfig`, `recv_batch`, `FlushTracker`, `RotationStrategy`, `NoRotation`,
and `WorkerState::process_batch`. The file worker drains at most 64 commands,
but each record still calls `WorkerState::handle_record`, then
`rust_extension/src/handlers/file/io_utils.rs::write_record`. The latter writes
a line and increments the periodic-flush counter. `HandlerConfig` in
`rust_extension/src/handlers/file/config.rs` exposes queue capacity, flush
interval, and overflow policy, but no batch capacity. The default flush
interval is one; preserving it limits file batching gains with default settings.

`rust_extension/src/stream_handler/worker.rs::run_stream_worker` still receives
one command at a time. `handle_record_command` formats, writes, and flushes
each record. `handle_flush_command` flushes and reports deferred drop warnings
before sending its acknowledgement. `rust_extension/src/stream_handler/mod.rs`
owns construction and detached Python flush/close methods. Its guarded worker
drops resources before announcing completion. File workers similarly use
`CompleteOnDrop` and `TerminalStatus`. Neither path may acquire an
unconditional join during this work. Timed-out callers can return while workers
keep writing.

Reuse `rust_extension/src/sync` channel abstractions, including the Loom test
configuration, rather than importing a second channel implementation.
`rust_extension/src/handlers/file/worker_batch_tests.rs` already covers bounded
receives and ordered flushes. Integration suites include
`rust_extension/tests/file_handler_tests.rs`,
`rust_extension/tests/stream_handler_flush_tests.rs`, and
`rust_extension/tests/stream_handler_shutdown_tests.rs`. Python coverage lives
in `tests/test_file_handler.py`, `tests/features`, and `tests/steps`; extend
those conventions rather than inventing another runner.

Criterion 0.8, rstest 0.28, and proptest are already Rust development
dependencies. Pytest, pytest-bdd, and syrupy are available to Python tests.
Rust rstest-bdd and insta require explicit development-dependency additions.
The approved implementation may add those two frameworks and rstest-bdd's
matching macro crate, with compatible caret requirements and lockfile updates.
Choose versions compatible with the pinned toolchain and rstest during EP-M1;
record the resolved versions. No production dependency is authorized.

After the 2026-12-03 rebase, the toolchain is pinned to Rust 1.100.1 with Linux
`mold` flags. Borrow-checker posture is presently unknown: no Polonius option
was observed, and a future stable compiler must not be classified by its
channel alone. Run the rust-router posture canary before any borrow-sensitive
workaround. This design requires no unsafe code or special borrow-checker mode.

Wyvern reconnaissance inspected worker, test, configuration, and guide
surfaces. CodeGraph was unavailable; Leta reported no attached workspace.
Targeted source inspection supplied the evidence, exchanged through context pack
`pk_ju4kbcef`. The historical issue-436 shutdown ExecPlan exceeded its 20-file
limit with 25 Rust source files plus three Python tests as cross-cutting
lifecycle work expanded. That was explicitly authorized scope growth, not a
reusable waiver. The smaller 2.1.2 and issue-435 plans' five-file/300-line
budgets do not describe this two-worker, multi-framework task. The budgets
below account for shared helpers, worker splits, lifecycle fixtures,
benchmarks, and documentation.

## Conformance basis

There is no separate terms-of-reference document for this task. The following
sources were inspected at the base revision:

- `docs/roadmap.md`, item 2.3.4: real file/stream batching and measurable gains.
- `docs/adrs/adr-0004-batching-optimizations-in-consumer-threads.md`, phase 1:
  receive plumbing is shipped; write batching and benchmarks remain open.
- `docs/rust-multithreaded-logging-framework-for-python-design.md`, sections
  3.4, 3.5, and 5.4: worker ownership, flush boundaries, and batching.
- `docs/configuration-design.md`: existing handler construction conventions.
- `docs/users-guide.md` and `docs/developers-guide.md`: observable contracts
  and development practices.
- `docs/rust-testing-with-rstest-fixtures.md`,
  `docs/rust-doctest-dry-guide.md`, and `docs/multithreading-in-pyo3.md`:
  fixtures, executable examples, and interpreter/thread ownership. The last
  document contains historical PyO3 guidance; current source uses `py.detach`.
- `docs/documentation-style-guide.md` and `AGENTS.md`: document structure,
  Oxford spelling, source size, and sequential gates.

REQ-ORDER means identical ordered line bytes and flush barriers; EP-M2 and
EP-M3 discharge it through scripted writers and end-to-end output tests.
REQ-BOUND means bounded non-blocking drain and preserved close/deadline/drop
behaviour; EP-M1 and EP-M3 discharge it through receive and lifecycle tests.
REQ-IO means real vectored writes with safe partial-progress handling; EP-M2
and EP-M3 discharge it through fault injection and writer call evidence.
REQ-PERF means measurable gains in both workers; EP-M4 discharges it with
completed-output Criterion measurements. REQ-DOC means accurate architecture,
configuration, user, and developer guidance; EP-M4 reconciles every source.

ADR 0004 currently selects contiguous `Vec<u8>` plus `write_all` and defers
vectored writes until `write_all_vectored` stabilizes. The explicit task asks
for vectored I/O. D1 proposes an amendment, requiring approval of this plan;
implementation must not silently substitute contiguous writes and claim REQ-IO
complete. The linked phase anchor in the request differs from the local ADR
heading; use its actual phase 1 heading when adding document links.

## Constraints

Implementation starts only after explicit user approval. Preserve formatted
bytes, trailing newline behaviour, accepted-record order, overflow policy,
queue capacity, flush result shape, and bounded caller waits. Batching adds no
promise of atomic multi-record writes, disk synchronization, or delivery on
worker panic. Keep Python formatting on the worker and blocking Python waits
outside the global interpreter lock.

Preserve file periodic flushing by record count, including zero (disabled),
one, and intervals crossing receive-batch boundaries. Preserve rotation's
before-each-record contract. Stream automatic flushing may occur once per
nonempty record segment rather than once per record; document this intentional
visibility change. An explicit flush divides segments and precedes later work.

Use safe stable `Write::write_vectored`; do not require unstable
`write_all_vectored`, swap channels, bypass compiler admission, or introduce
runtime dependencies. Source files must stay within 400 lines; move coherent
helpers and tests when needed. No compatibility facade is needed for moved
internal helpers: update all callers together. Existing public batching names
must be surveyed for actual consumers before changing exported paths.

## Tolerances (exception triggers)

Compare implementation changes against the approved plan commit, recorded at
execution start. Count additions plus deletions (churn), excluding every
`docs/execplans/**` file. Use `git diff --numstat <approved-plan-commit>` and
`git diff --name-only <approved-plan-commit>` at every milestone. Classify each
whole file exactly once: Rust/Python source, tests, feature specifications,
benchmarks, Makefile, and executable scripts are code; manifests, lockfiles,
and declarative settings are configuration; other prose is documentation. There
are no generated-file exclusions apart from ExecPlans.

Allow up to 30 code files/2,400 lines, five configuration files/500 lines, and
seven documentation files/700 lines. These independent budgets include roughly
one-third contingency for worker extraction and multi-framework fixtures. Spare
capacity in one category cannot offset another. Escalate on exceeding any
budget, adding a runtime dependency or public Python option, changing lifecycle
or rotation semantics, or needing to weaken performance acceptance. There is no
wall-clock limit. After three failed attempts at the same design obligation,
record the evidence and proposed alternatives before further redesign. A
material deviation sets status BLOCKED until explicitly accepted.

## Proposed design and decision log

D1 (2026-11-30, proposed): implement a small stable-Rust write-completion
helper using `write_vectored`, rather than waiting for the convenience method
to stabilize. Amend ADR 0004's proposed direction and design section 5.4 during
EP-M1, preserving the history of its contiguous-buffer choice. This is the
substantive decision record; no unrelated ADR renumbering is authorized. The
official Write contract confirms that vectored writes can be short and that the
default implementation writes only the first nonempty slice.[^1]

D2 (2026-11-30, proposed): extract the existing receive helper and checked
configuration into `rust_extension/src/handlers/batching.rs`, registered in
`handlers/mod.rs`. Generalize `recv_batch<T>` over `crate::sync::Receiver<T>`
and accept `BatchConfig`, eliminating the redundant raw-zero-capacity branch.
It blocks for the first command, then only uses `try_recv` until empty,
disconnected, or capacity reached. Capacity counts commands, including flushes.
Retain default 64 and capacity-one operation. Wire both worker configurations
internally; no Python knob or configuration-file grammar change is required.

D3 (2026-11-30, proposed): place shared byte submission in
`rust_extension/src/handlers/batch_io.rs`. Own formatted strings with exactly
the existing appended newline and borrow them as `IoSlice`s for each
submission. Track the consumed prefix as slice index plus byte offset. Retry
`Interrupted` without advancing; turn zero progress with remaining bytes into
`WriteZero`; return other errors, including `WouldBlock`, without spinning.
Split calls into at most 64 nonempty slices so a caller-supplied huge batch
capacity does not become an unbounded operating-system vector array. Reuse
bounded scratch storage; do not reserve directly from an unchecked large
allocation request. Formatting segments contain at most 64 records and 256 KiB
of completed formatted bytes. Format the next record once; if it would exceed
the byte ceiling, submit the current segment before retaining it in the next
segment. One oversized record remains valid and is submitted alone. Peak
formatted storage is thus one bounded segment plus one record of unrestricted
size. The receive vector remains bounded by configured command capacity, not
this byte ceiling; grow it from received items rather than eagerly reserving an
arbitrarily large configured capacity.

On a terminal write error, return the accepted-byte prefix, completed-record
count, and first unfinished record index. Never replay accepted bytes. Discard
the remainder of exactly that unfinished record, even when its accepted offset
is zero, warn through the existing handler path, and resume strictly at its
successor. This includes errors before the first byte and exactly after a
previous record newline, and prevents infinite retries of a failing record.
This matches best-effort per-record processing. Count only completely written
records for file periodic flushing. Explicit flush reports its own flush result
as today; do not quietly introduce sticky delivery-error semantics.

D4 (2026-11-30, proposed): split each command batch at explicit flushes and
file periodic-flush boundaries. Submit preceding bytes before flushing, reset
the file tracker only as current explicit-success semantics require, and
acknowledge before processing later commands. Preserve pending-drop warning
ordering on the stream. A stream segment gets one automatic flush attempt if
any records completed, including a completed prefix followed by a terminal
write error. Failed-record prefix bytes remain best-effort output and are not
rolled back; terminal disconnection drains queued commands and makes the
existing final flush attempt inside the existing completion guard.

D5 (2026-11-30, proposed): preserve rotation without predicting future file
positions. Give the rotation strategy an explicit batching permission whose
conservative default is one record, with only `NoRotation` permitting grouped
submission. Permission certifies that the callback has no record-dependent side
effects and authorizes omitting its no-op calls for grouped records.
Rotation-capable strategies retain their before-write call followed by the
corresponding record write; update implementations and tests together. This
capability expresses a real semantic distinction, not a temporary dual
implementation. File throughput acceptance targets `NoRotation`; rotating-file
correctness remains required. No default flush-interval change is proposed.

D6 (2026-11-30, proposed): use generated properties for byte-prefix accounting
and command ordering, plus real writer/channel integration. No new business
axioms or unbounded mathematical guarantee are introduced. Verus would not
prove operating-system I/O or thread scheduling, so this plan has no Verus
milestone. If a later design introduces a pure contractual kernel requiring
proof, seek approval for a revised milestone with its exact verification
command, executable bridge, satisfiable premises, and negative control.

D7 (2026-12-07, implemented): represent the accepted prefix as a `Cursor` of
(record index, byte offset) rather than as a separate byte count. D3 asked for
"the accepted-byte prefix, completed-record count, and first unfinished record
index"; `Submission::Failed` returns the completed-record count, the first
unfinished record index, and that record's accepted offset. The byte count is
derivable from the cursor and the segment, and carrying both would create two
accounts of one position that could disagree. The worker consumes record
granularity only: it drops the unfinished record and resumes at its successor.

D8 (2026-12-07, implemented): the acceptance benchmark adds a preloaded, gated
saturated-consumer case as EP-M4 specifies, alongside the end-to-end producer
case. `benches/support/handler_batching_gated.rs` closes a gate the worker must
pass before its first write, enqueues a full burst, waits until the worker is
provably blocked, starts timing, releases the gate, and stops at the flush
acknowledgement. Without this case the measurement includes producer enqueue
cost, which dominates at 256-byte records and hides the consumer-side effect
batching exists to produce. The end-to-end case remains reported separately as
a diagnostic.

## Verification plan

The abstract input is a FIFO sequence of record and flush commands, a positive
command capacity, formatted byte strings, and a scripted writer response
sequence. A successful writer call accepts a prefix of the offered bytes. A
terminal error can leave a partial record; no rollback of external bytes is
possible. Successful completion means the concatenation of completed records is
byte-identical to sequential formatting, in FIFO order.

AXIOM-CHANNEL trusts crossbeam and the repository's Loom seam to deliver queued
commands in channel order and disconnect only after senders disappear.
AXIOM-WRITE trusts `Write` to report the actual accepted prefix and not consume
bytes on an error. AXIOM-RUNTIME assumes eventual scheduling and returning
formatter/writer calls for worker completion; caller timeout tests must also
cover violations of that progress assumption. These external contracts are
trusted boundaries, not claims to have verified third-party internals.

INV-COLLECT: each successful receive returns 1..capacity commands, preserves
order, and adds no dwell after the first. Extend existing rstest cases with
capacities 1, 2, and 64, exact/overfull queues, empty connected queue, and
nonempty disconnected queue. Use synchronization barriers, not sleeps, to show
a single available record proceeds while the sender stays alive. Generalized
helper tests must exercise both command types and the Loom feature lane.

INV-PREFIX and lemma L-ADVANCE: advancing the cursor by the accepted byte count
removes exactly that prefix, including progress inside a slice and across empty
slices. Use proptest over 0..128 slices, 0..256 bytes per slice, and positive
short-write schedules interspersed with interruptions and terminal errors.
Compare the actual production helper against a simple flattened-byte oracle for
error-free completion. For terminal errors, the oracle concatenates accepted
prefixes and skips failed-record suffixes, then resumes after the failed
record; it must not require delivery of discarded bytes. Test persistent errors
at zero progress and exact record boundaries, zero writes, all-empty input,
scalar-only `Write` fallback, and errors at record/newline boundaries
explicitly with rstest. Require an event log proving no call follows a terminal
error within that attempt. A seeded cursor reset must duplicate bytes and fail;
an advance-by-one mutation must fail the oracle. Record seed, case classes, and
failure evidence; do not filter away errors.

INV-BARRIER: a flush acknowledgement follows all preceding submission attempts,
the flush, and any deferred warning; no later record is written before that
acknowledgement. Generate bounded command sequences with proptest and compare
writer/flush/ack event traces to a sequential model. Include consecutive,
leading, and trailing flushes; dropped acknowledgement receivers; failing
flushes; and channel disconnection mid-batch. A mutation acknowledging before
submission must fail a gated writer test. This is sampled ordering evidence,
not an exhaustive proof of all schedules.

INV-FILE: periodic counts and rotation boundaries preserve current semantics.
Use rstest tables for intervals 0, 1, 2, and 64; partial writes; failed
flushes; and explicit resets. Compare rotating output files at size thresholds
and across batch boundaries against capacity-one output. Add stream traces for
A complete, B partial/error, no later records; and A complete, B
zero-progress/error, C complete. Assert flushing of the completed prefix and
bounded progress. A mutation counting one batch as one record must fail. Reuse
the existing lifecycle/Loom tests to check completion and owned-resource
destruction; add deterministic worker tests for records followed by close while
a write is blocked.

INV-OUTPUT: line bytes, Unicode, empty messages, embedded newlines, and
formatter output remain identical. Add insta snapshots of deterministic
message-only Rust output and syrupy snapshots of the equivalent Python
workflow. Exclude volatile timestamps by choosing a deterministic formatter,
not by removing meaningful content from assertions. Pytest and pytest-bdd
exercise public file persistence and captured stream output after flush and
close. Subprocess end-to-end tests cover real stdout/stderr and reopened files;
construct child environments explicitly and assert accepted-record counts, not
just substrings.

Run focused Rust tests with
`cargo test --manifest-path
rust_extension/Cargo.toml --no-default-features --features python,test-util
batch`
and Python tests with the repository test-util environment described under
Concrete steps. Select matching names for all newly added tests. Use rstest-bdd
for the new Rust scenarios, adding compatible development requirements in
EP-M1, and pytest-bdd for Python scenarios. No Python-owned algorithm changes,
so Hypothesis duplicates no independent invariant here; proptest exercises the
Rust algorithm used by Python.

Suggested specification for
`rust_extension/tests/features/handler_batching.feature` and matching public
scenarios in `tests/features/handler_batching.feature`:

```gherkin
Feature: Ordered batched handler output
  Scenario: Flush separates two groups of records
    Given a worker with two records followed by a flush and a third record
    When the worker drains the ready commands
    Then the first two records are submitted before the flush acknowledgement
    And the third record is submitted after that acknowledgement

  Scenario: A short write retains the unwritten suffix
    Given a writer that accepts only part of each submitted byte sequence
    When a batch containing Unicode and empty messages is written
    Then every expected byte appears exactly once in order

  Scenario: Close drains a queued tail
    Given a handler with accepted records waiting in its queue
    When the last sender closes and the writer makes progress
    Then all queued records are attempted before worker completion
```

The short-write scenario is Rust-specific; Python scenarios use externally
observable output, successful flush, close, and overflow behaviour rather than
exposing private worker controls. Each invariant needs a named failing test
before implementation and passing evidence afterwards.

## Milestones

### EP-M1: Establish the baseline and shared receive contract

After approval, record the approved commit and run existing focused handler
unit and behavioural tests before changes. Add Criterion `handler_batching` and
`handler_batching_single` targets sharing support and capacity-one baseline
coverage, plus deterministic fixtures for writer calls and received commands.
Introduce the authorized test-only frameworks. First demonstrate the new
shared-helper/stream-drain tests failing for the missing behaviour, then
extract the existing helper and wire both workers while retaining per-record
I/O. Update every internal caller together. Amend ADR 0004 and design section
5.4 to distinguish approved intent from completed work. Do not check off its
remaining implementation entries yet.

Acceptance: REQ-BOUND tests pass, existing lifecycle/output tests pass,
baseline benchmark completes with verified output counts, and all milestone
gates pass. Commit this coherent plateau. REQ-IO and REQ-PERF remain open.
Recovery is a revert of this commit; no persisted format or migration is
introduced.

### EP-M2: Complete vectored writes and integrate file batching

Add failing rstest/proptest cursor and scripted-error tests, implement the
shared helper, then integrate `NoRotation` segments with record-count periodic
flushes. Preserve conservative rotation dispatch. Split oversized worker/test
modules rather than suppressing size or complexity checks. Add Rust BDD and
insta evidence. Validate the real file writer as well as scalar fallback
writers.

Acceptance: INV-PREFIX, INV-FILE, and file INV-BARRIER pass; partial writes
never replay accepted bytes; rotation and default interval-one behaviour remain
unchanged. Full gates pass before the file-batching commit. Stream vectored I/O
and performance closure remain open. Recovery reverts this milestone while
retaining the shared receive plateau.

### EP-M3: Integrate stream batching and cross-language workflows

Add failing stream segment and deferred-warning ordering tests. Use the shared
helper in `run_stream_worker`, flushing each nonempty segment. Preserve guards,
formatter ownership, detached waits, and terminal flush. Add Python pytest,
pytest-bdd, syrupy, and subprocess workflow tests for both handlers. Exercise
capacity-one, burst, isolated record, flush error, and concurrent close cases.

Acceptance: REQ-ORDER, REQ-BOUND, and REQ-IO pass across both handlers and the
existing feature matrix. The writer call fixture observes actual multi-slice
calls on queued bursts. The capacity-one case remains a valid baseline. All
gates pass before committing. Recovery reverts stream integration and its
contract documentation together; performance acceptance remains open.

### EP-M4: Demonstrate improvement and reconcile documentation

Use `rust_extension/benches/handler_batching.rs`, Criterion's `Throughput`, and
`iter_custom` where needed to time completed work across threads. Keep worker
startup, record generation, file creation, and cleanup outside timed regions.
Time submission through acknowledged flush, including worker formatting and
writes. Preload a gated worker for the saturated-consumer case; start timing
before releasing that gate and include completion. Report this separately from
an end-to-end producer case. Never time enqueue-only success.

Compare capacities 1 and 64 with identical formatter, payload corpus, queue,
writer, flush interval, and sample counts. Use file intervals 0 and 64 for
throughput, and interval 1 as a documented conservative control. Stream
capacity-one flushes each record; batch mode flushes each segment as designed.
Include 32-byte, 256-byte, and 4-KiB messages, Unicode, isolated-record
latency, explicit-flush-heavy traffic, and sustained bursts. Count
accepted/completed records and require no drops in measured throughput
workloads.

The acceptance workload is declared in advance: sustained 256-byte records,
capacity 64 versus 1, file interval 64, and the stream segment-flush policy.
Use the production `BufWriter<File>` stack and buffer capacity over a real
temporary file on the normal filesystem, with the same worker construction in
both arms, and a non-terminal OS-backed stream sink with a draining reader;
in-memory counting writers are diagnostic controls, not the sole performance
evidence. A bare `File` is also diagnostic only. Count wrapper calls and
underlying writes separately where practical: `BufWriter` already coalesces
writes, so fewer trait calls do not establish fewer system calls. Verify output
outside timing and bound files per sample with cleanup. Keep build output out of
`/tmp`.

Run three paired comparisons, alternating baseline/candidate order on the same
host and filesystem. Retain Criterion's 95% confidence intervals and raw sample
artefacts. Require the lower bound of the throughput improvement to exceed zero
for both declared workloads in each pair; report the effect size rather than
inventing a universal percentage. Capacity variants need an explicit paired
comparison using identical benchmark IDs with saved baselines; Criterion does
not automatically compare differently named benchmarks.[^2] Define two small
bench entrypoints with `harness = false`: `handler_batching` passes capacity 64
and `handler_batching_single` passes capacity 1 to shared
`rust_extension/benches/support/handler_batching.rs` routines. Both produce
identical benchmark IDs and use the same Cargo target directory, so Criterion
can compare saved baseline samples without runtime environment access. Keep raw
logs and each pair's Criterion output before the next run overwrites it. For
reverse-order pairs save the batched baseline and compare single mode; require
a strictly positive time-change interval there, versus a strictly negative
time-change interval for batched versus single. Convert each time interval to a
throughput-ratio interval with reciprocal endpoints. Record CPU, OS, toolchain,
revision, sink, filesystem, concurrency, commands, and samples. If contention
makes evidence inconclusive, repeat under comparable load; do not mark success
or relax acceptance. A persistent failure requires a design review.

Update `docs/users-guide.md` with stream flush timing, unchanged file
intervals, explicit flush guarantees, timeout caveats, and output preservation.
Update `docs/configuration-design.md` to distinguish internal batch capacity
from public queue capacity; update architecture section 5.4 and ADR 0004 with
actual implementation and measured results. Update `docs/developers-guide.md`
with partial-write conventions, test seams, and reproducible benchmark
commands. Only then mark roadmap 2.3.4 `[x]` (done), and mark corresponding ADR
phase 1 items complete. Use the mapsplice skill for the roadmap edit. All gates
pass before the final milestone commit. Restore the open roadmap status if
delivery is reverted. Network and logger batching remain separate work.

## Concrete steps and validation

Run from the repository root. Load `codegraph-mcp`, `python-router`,
`rust-router`, and `execplans`; route performance work to
`rust-performance-and-layout`, tests to `rust-unit-testing` and
`python-testing`, and generated invariants to `proptest`. Use `firecrawl-mcp`
for upstream API research, `commit-message` for commits, `pr-creation` for
publication, and `pr-babysitting` only when implementation review/delivery is
requested. Use Wyvern for read-only reconnaissance, context_pack for shared
source evidence, and scrutineer for sequential gates.

For every code milestone, run formatting, format checks, lint, type checks,
tests, and document checks sequentially. Capture terminal exit codes with
`pipefail`; queued, interrupted, or truncated runs are not passes. For example:

```bash
set -euo pipefail
make fmt 2>&1 | tee /tmp/femtologging-234-fmt.out
make check-fmt 2>&1 | tee /tmp/femtologging-234-check-fmt.out
make lint 2>&1 | tee /tmp/femtologging-234-lint.out
make typecheck 2>&1 | tee /tmp/femtologging-234-typecheck.out
make test 2>&1 | tee /tmp/femtologging-234-test.out
make markdownlint 2>&1 | tee /tmp/femtologging-234-markdownlint.out
make nixie 2>&1 | tee /tmp/femtologging-234-nixie.out
```

Stop the sequence at a failed gate, fix the cause, and rerun affected gates on
the resulting candidate. Use distinct milestone log suffixes to retain
evidence. Use the clean Git environment prescribed by AGENTS.md for dependency
fetches; use the shared Cargo cache and compiler admission. Check disk space
before benchmarks and stop on exhaustion. Do not manage host compiler services.

The new benchmark targets will support this first paired comparison. Criterion
prints the time-change confidence interval and significance verdict; retain
those results for each identical workload ID rather than averaging unlike
sinks. Repeat with distinct saved baseline names and reversed order as above:

```bash
cargo bench --manifest-path rust_extension/Cargo.toml \
  --no-default-features --features python,test-util \
  --bench handler_batching_single -- --save-baseline single-pair-1
cargo bench --manifest-path rust_extension/Cargo.toml \
  --no-default-features --features python,test-util \
  --bench handler_batching -- --baseline single-pair-1
FEMTOLOGGING_EXPECT_TEST_UTIL=1 \
  UV_CONFIG_FILE="$PWD/.github/uv-test-util.toml" \
  uv run --locked pytest -v tests/test_handler_batching.py
```

At EP-M1 through EP-M3, execute the existing Loom models separately from
ordinary tests, using the checked runner below. Every expected model must
actually pass; compiling models or passing runner unit tests is insufficient.
The three-preemption bound is schedule exploration, not an unbounded proof.

```bash
RUSTFLAGS="--cfg loom -C link-arg=-fuse-ld=mold" LOOM_MAX_PREEMPTIONS=3 uv run --script \
  scripts/run_loom_models.py --expected rust_extension/tests/heavy/loom-models.txt -- \
  cargo test --release --manifest-path rust_extension/Cargo.toml \
  --no-default-features --test heavy loom_ -- --include-ignored
```

`make test` must discover the new Rust BDD integration target and Python step
module as well as unit/property/snapshot tests. Snapshot updates require
inspection of the exact line bytes; blanket acceptance is not evidence. During
red-green-refactor, capture the expected missing-behaviour failure, implement
minimally, rerun focused tests, then run all gates. Do not commit failing tests
or expected-failure markers. At each plateau, check requirement traceability,
budgets, and upstream assumptions before committing.

Planning-only validation uses formatting, format checks, Markdown/spelling,
Mermaid validation, and `git diff --check`; no feature or benchmark results are
claimed by this document. Publish a draft PR with `Plan:` and `(2.3.4)` in the
title, a branch-wise link to this plan, and the Lody session in References.
Implementation approval remains outstanding after that PR is created.

## Risks

Partial writes can corrupt output if cursor progress is wrong (high impact,
medium likelihood); counter with production-helper properties and seeded
faults. File flush interval one can erase most throughput gains (high
likelihood); retain it and publish its control result instead of changing
defaults. Rotation can observe stale positions with pending buffers (high
impact); permit batching only for explicit non-rotating strategies. Formatting
all records in a segment before submission can delay the first record and lose
pending formatted records on panic (medium impact); bound the segment, preserve
panic completion signalling, and make no zero-latency or panic-delivery claim.
Large individual records remain potentially expensive. Generic writers may
implement only scalar fallback (high likelihood); require correctness there and
measure actual OS-backed sinks separately.

## Progress

- [x] (2026-11-30) Branch/session setup and Wyvern source survey completed.
- [x] (2026-11-30) Initial approval-gated design and verification plan drafted.
- [x] (2026-11-30) Six expert perspectives reviewed; corrections applied.
- [x] (2026-11-30) Planning validation sequence established; terminal gate
  results are recorded in the draft PR before publication.
- [x] (2026-11-30) Plan prepared for draft PR publication; delivery metadata
  and terminal validation results will be recorded in the PR.
- [x] (2026-11-30) Explicit implementation approval recorded; approved commit
  `fde6952c21e4d07366b1bc15b09cdce72b530642`.
- [x] (2026-12-03, completed 2026-12-07) EP-M1 shared receive contract. The
  helper and `BatchConfig` live in `handlers/batching.rs` and are wired into
  both workers; `recv_batch` is generalized over `crate::sync::Receiver<T>`.
  The per-record I/O this milestone retained was replaced by EP-M2 and EP-M3,
  whose evidence below covers the same receive path. Baseline focused suites
  passed before the change at the approved commit.
- [x] (2026-12-07) EP-M2 vectored file batching implemented.
  `handlers/batch_io.rs` now owns a bounded `Segment` (64 records, 256 KiB), a
  cursor-based `write_vectored_all`, and `submit_segment`, which drops exactly
  the unfinished record and resumes at its successor. The file worker groups
  records only when `RotationStrategy::groups_records()` returns true (default
  `false`, `NoRotation` only), splits segments at explicit flushes and at
  periodic-flush boundaries computed by `FlushTracker::records_until_flush`,
  and counts only completed records. `FlushTracker` moved to
  `handlers/file/flush_tracker.rs` so `worker.rs` stays within 400 lines. New
  evidence: 13 rstest grouping cases (intervals 0/1/2/3/64, capped writers,
  rotation permission, failing-record resumption, explicit-flush reset), three
  rstest-bdd scenarios driven through the public handler, and an insta snapshot
  of deterministic message-only output. The no-default-features lane, which CI
  had failed on at the checkpoint, now compiles and passes.
- [x] (2026-12-07) EP-M3 stream batching and cross-language workflows
  implemented. The stream worker uses the same `Segment` and vectored
  submission, splits at flush commands, flushes a segment once when at least
  one record completed, and drops wholly failed segments without a redundant
  flush. Python evidence: `tests/test_handler_batching.py` (snapshot, burst
  ordering, capacity independence, captured stderr, subprocess with explicit
  environment and reopened file) and `tests/features/handler_batching.feature`
  with pytest-bdd steps. All eight Python cases pass.
- [ ] EP-M4 measured improvement, documentation, and roadmap closure complete
  (BLOCKED: the file-throughput acceptance is not met; see Outcomes).
  Documentation now describes the implemented behaviour (users guide sections
  for file and stream writes, configuration-design batch-versus-queue
  distinction, ADR 0004 amendment, design section 5.4, developers-guide
  partial-progress and benchmark sections).

  Method. The preloaded gated case D8 was measured with Criterion (50 samples,
  5 s measurement) at 256-byte records, capacity 1 versus 64, file flush
  interval 64, the production `BufWriter<File>` over a temporary file, and a
  socket pair with a draining reader for the stream. A pair is valid when the
  arms' start loads differ by less than four and the second arm ends below a
  declared bound. The acceptance set (pairs and the exact rule, recorded at
  `/tmp/femtologging-234-acceptance-rule.txt` during the run) was registered
  before the pairs were observed; its inclusion rule was relaxed once, before
  any pair under the amended rule, because the host never fell below the
  original load cap.

  Acceptance set results (throughput improvement, reciprocal of the reported
  time-change interval):
  - Pair 1 (loads 11.65/12.20): file +10.2%..+21.1% PASS; stream +276%..+342%
    PASS.
  - Pair 2 (loads 18.74/17.25): file -2.0%..-13.1% FAIL; stream +208%..+298%
    PASS.
  - Pair 3 (loads 18.48/16.50): file -3.7%..-13.4% FAIL; stream +240%..+348%
    PASS.
  The file criterion is therefore not met: one of three pre-registered pairs
  gives a strictly positive lower bound, and two give a strictly negative one.

  Supporting pairs outside the acceptance set: at loads 7.5/8.7 file was
  +9.3%..+41.7% and at 11.8/14.0 file was +10.0%..+20.4%; at 11.0/11.4 file was
  -1.3% with a confidence interval spanning zero. A reverse-order pair at loads
  17.5/18.7 was contaminated by scheduler interference (one arm's gated time
  rose about fivefold with a tight interval) and is excluded.

  Those intervals were measured before the harness correction and are
  superseded. They showed a large stream gain and a file result that changed
  sign with host load, but the gate then sat after the first segment had been
  formatted, so neither can be final. The corrected harness holds the worker
  before its first receive and is being re-measured. The end-to-end producer
  case shows file parity (batched-vs-single throughput -3.3%, CI [-12.5%,
  +4.3%]), consistent with a `BufWriter` that already coalesces the syscalls
  batching would otherwise save.

- [x] (2026-12-09) Completeness assessment received from CodeRabbit on
  `28737aca`; verdict "the approved plan is not complete". Dispositions:
  1. EP-M4 file acceptance unmet: retained as the blocking decision above.
  2. Benchmark asymmetry: confirmed and fixed. The gate now blocks the
     worker's formatter before its first formatting call
     (`GatedFormatter`), so every arm stops at the same first-record
     boundary instead of the capacity-64 arm pre-formatting a segment.
     Records are built before the timed region in the end-to-end case, and
     the declared adjacent workloads were added: file flush intervals 0 and
     1, Unicode payloads, isolated-record latency, and explicit-flush-heavy
     traffic. A fresh acceptance set must be measured with the corrected
     harness; the earlier intervals are superseded.
  3. Fault and barrier verification: the byte-prefix property now generates
     up to 128 slices of up to 256 bytes; a byte-budget property covers
     terminal errors with a discard-only-the-failed-record oracle; an rstest
     pins that discard; a generated command-sequence model compares writer
     and acknowledgement event positions with a sequential model; and
     stream partial-error traces cover a completed prefix followed by a
     terminal error and a zero-progress failure followed by a later record.
     Mutation evidence, recorded with `make`-free focused runs:
     a cursor reset (`advance` returning its input) fails
     `accepted_bytes_match_the_flattened_oracle`; advancing one byte too far
     fails the same property; the restored source passes. Logs:
     `/tmp/femtologging-234-logs/mutation-a.log` and `mutation-b2.log`.
  4. Public flush contract: corrected in the users guide for both handlers.
     An acknowledgement covers prior submission attempts and the flush
     result, not delivery of every record.
  5. Subprocess workflow: a stream-handler child now runs against real
     stderr, with its output and accepted-record count asserted; the file
     child's misleading "written to stderr" message is corrected.
  6. Plan status and budget: the header now states BLOCKED at EP-M4, EP-M1
     is marked complete, and the code-budget overrun is recorded as a
     second decision requiring explicit acceptance.

## Surprises & discoveries

The file receive helper and configuration already exist, but stream receive
batching does not. ADR 0004 accurately leaves real batch writes open while some
of its prose describes shared plumbing more broadly than the current source.
The implementation must reuse and generalize existing code rather than add a
second batching abstraction. Upstream stable `write_vectored` supports the
requested design even though its all-buffers convenience method is unstable.

## Outcomes & retrospective

The community review covered Pandalump (architecture), Wafflecat
(alternatives), Telefono (contracts), Doggylump (reliability), Buzzy Bee
(performance), and Dinolump (maintainability). The review clarified
error-boundary progress and prefix flushing, constrained rotation permission
and formatting storage, bound benchmarks to production buffering, selected
paired baseline commands, and added actual Loom execution. All identified
design findings were incorporated. The retained trade-off is unchanged default
file flushing versus larger gains at explicitly configured intervals.

Planning has identified the implementation gap, explicit ADR amendment,
verification obligations, and measurable completion criteria. No
implementation, performance gain, or feature completion has been claimed.
Record review resolutions, validation evidence, and milestone outcomes here as
they occur.

Implementation of EP-M1 to EP-M3 is complete and pushed. Their evidence is
recorded in Progress. EP-M4's documentation is complete; its measured
acceptance is partially demonstrated and is blocked on a design decision.

Design review of the file measurement (2026-12-08): under the declared workload
the file worker owns a `BufWriter<File>` whose 8 KiB buffer already coalesces
small writes, so capacity one already issues about one kernel write per 8 KiB
and capacity 64 issues about one `writev` per 17 KiB segment. The system-call
counts are the same order; batching saves worker dispatch, not I/O. The stream
worker has no such buffer, so each record at capacity one is a kernel write and
the gain is large and reproducible. The gated consumer case isolates this
correctly and showed both workers improving in the one pair whose arms saw
comparable load.

The acceptance rule required a positive lower bound for the file worker in each
of three pre-registered pairs. The first measured set, later superseded by the
harness correction, gave one pass and two failures, with the file arm slower by
2% to 13% at the higher loads tested. The corrected harness must produce a
fresh set before either worker's criterion is claimed; its earlier stream
intervals are superseded too. What remains established is the mechanism below
and the fact that the pre-correction file effect was within noise and sometimes
negative.

Tolerance breach (2026-12-09, reconciled against the delivered head). The
approved plan allows 30 code files and 2,400 lines of churn, five configuration
files and 500 lines, and seven documentation files and 700 lines. Measured as
the diff from the merge base with `origin/main` to this head, excluding
ExecPlans:

- code: 37 files and 4,918 lines, counting Rust and Python sources, feature
  specifications, benchmarks, and the 20 snapshot lines, as the classification
  requires. Both the file and line budgets are exceeded.
- configuration: 1 file and 14 lines, within budget.
- documentation: 5 files and 232 lines, within budget.

The code overrun is a material deviation requiring explicit acceptance in its
own right; nothing was silently relaxed, and no file was reclassified to fit.
It comes from the two workers' shared helpers, the multi-framework verification
the plan mandates (proptest, rstest-bdd, insta, pytest-bdd, syrupy), and the
benchmark harness.

The options are: (1) amend the file criterion with explicit approval, for
example to "no regression beyond the measured interval, plus strictly fewer
worker submissions per record", keeping the stream's positive criterion; (2) a
design change that targets the file worker's per-record cost in a way that
survives load, for example a bounded segment that reduces dispatch without
holding 64 formatted records across a preemption; or (3) deliver with EP-M4
open and roadmap 2.3.4 unchecked. Changing an approved acceptance criterion is
not the implementation's decision to make, so this plan remains BLOCKED at
EP-M4 until one of those is chosen.

Option 2 was tested as a bounded experiment. A 16-record segment keeps a
256-byte-record submission near 4 KiB, below the `BufWriter`'s default 8 KiB
capacity, so it is copied into the buffer rather than bypassing it with a
direct vectored write. A new acceptance set was registered before the change
was built, with the same pass criterion. Results (all batched-first):

| Pair    | Loads         | File                          | Stream            |
| ------- | ------------- | ----------------------------- | ----------------- |
| seg162  | 19.60 / 16.77 | +17.8%..+29.8% pass           | +200%..+227% pass |
| seg168  | 19.79 / 22.31 | -3.0%, CI spanning zero: fail | +145%..+185% pass |
| seg1610 | 16.50 / 20.18 | +8.2%, CI spanning zero: fail | +145%..+183% pass |

The 16-record cap removed the significantly negative file results seen at the
same loads with 64 records, but two pairs were null rather than positive, so
the pre-registered set still fails. As declared before the change, it was
reverted to the approved 64-record ceiling and recorded here. The experiment
supports the design diagnosis: keeping submissions inside the buffer avoids the
regression, but the remaining effect is too small to establish a positive lower
bound in every pair on this host. A future design change that targets the
per-record cost itself, rather than only the submission path, is the option
most likely to satisfy the criterion.

## References

[^1]: Rust standard library,
      [Write contract](https://doc.rust-lang.org/std/io/trait.Write.html),
    consulted through Firecrawl on 2026-11-30. Stable vectored writes allow
    partial progress and scalar fallback; the convenience method remains gated.

[^2]: Criterion,
      [command-line output](https://bheisler.github.io/criterion.rs/book/user_guide/command_line_output.html),
    consulted through Firecrawl on 2026-11-30. Reports confidence intervals,
    throughput, and changes against previous measurements.

Revision note (2026-11-30): Initial draft records existing receive plumbing,
proposes the stable vectored-write amendment, and separates implementation
approval from planning publication.

Revision note (2026-11-30, expert review): Applied the six-perspective review
corrections to progress/error contracts, memory bounds, production-equivalent
benchmarks, and executable gates. Implementation remains unapproved.

Revision note (2026-12-03, rebase): Replayed the planning commit unchanged onto
`0d5ea37eba885ab3fdce724e6999acf477cf1bb6` from `origin/main`, preserving the
uncommitted implementation in recovery refs and a verified stash. The only
restore conflict was in the stream worker: retain batching and incorporate the
target's borrowed acknowledgement parameter. The target's lockfile is retained.
The original inspected base remains historical; the current toolchain is
1.100.1. The rebased planning commit is
`2f3cb9f19a78cdbb034a99d629243982acaae54c`; range-diff confirms its patch is
unchanged. No throughput or feature-completion claim follows from the rebase.

Initial post-rebase validation (2026-12-03): `make check-fmt` and
`make typecheck` passed. `make lint` and `make test` exited 2. The test target
stopped at its Clippy prerequisite before executing the test suites. The
unintegrated `handlers/batch_io.rs` helper has seven unused-code diagnostics
and five indexing/slicing diagnostics under the target branch's stricter lint
policy. Logs are `/tmp/femto234-rebase-{check-fmt,typecheck,lint,test}.out`.

The restored stream implementation already groups contiguous bytes, crossing
the EP-M1 boundary that retains per-record I/O. The vectored helper has no
production caller. The requested rebase and gate repair preserve that existing
work as an incomplete checkpoint. Before advancing implementation, reconcile
the stream work with the approved EP-M3 error and memory bounds; do not treat
this checkpoint as EP-M1 completion or a substitute for EP-M2 integration.
Recovery refs under `refs/recovery/234-20261203/` and verified stash
`c5abecc9e2c5495dc70f509f47c363437b6dc199` remain available.

Revision note (2026-12-03, hook remediation): The follow-up request authorizes
fixing the failed checks. Keep the unintegrated vectored helper under
`cfg(test)` as a tested prototype, matching its actual callers until EP-M2
integrates it. Replace unchecked indexing with checked access and iteration; do
not suppress diagnostics or add a production call solely to remove dead code.
Correct the scripted-write oracle for zero progress and script exhaustion, and
add empty-record error-position coverage. These repairs do not complete
vectored file or stream integration, nor authorize a performance claim.
Benchmark setup now uses one contextual Criterion error boundary and an owned
`NamedTempFile` write capability, following the target's panic and filesystem
policies without lint suppressions.

Final code validation (2026-12-03): `make fmt`, `make check-fmt`, `make lint`,
`make typecheck`, and `make test` all passed. Logs are
`/tmp/femto234-hookfix4-{fmt,check-fmt,lint,typecheck,test}.out`. The test
target passed baseline, Python, log-compatibility, and tracing-compatibility
Rust configurations, including unit, integration, compile-contract, and
doctests. All 21 vectored-prototype cases passed, including the property test.
Python reported 2,588 passed, 17 skipped, and 72 snapshots passed, with one
multi-threaded `fork()` deprecation warning in the existing fork-dispatch test.
Performance acceptance and roadmap completion remain open.
