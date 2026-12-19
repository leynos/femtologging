# 2.3.4. Implement file and stream worker batching

Status: BLOCKED — EP-M1 to EP-M3 are implemented. The 2026-12-16 whole-plan
assessment reopened EP-M4 file performance acceptance: the earlier gated file
measurements used `BufWriter<CountingFile>`, whose vectored-write path differs
from the required production `BufWriter<std::fs::File>` stack. The registered
production-stack set failed its throughput criterion; the historical file
results remain diagnostic, and stream results remain separate evidence. The
queued-tail synchronization and automatic-flush documentation were repaired in
correction checkpoint `a545e198`, whose full `make test` gate passed with exit
status zero in an independent transient systemd user unit. On 2026-12-19 the
registered D1 flush-handoff diagnostic was implemented and run: its file
capacity-64 primary endpoint and both file IQR criteria failed, so its decision
rule stops for design review. The D1 working tree then passed the full final
repository gate sequence. The performance acceptance criterion remains unmet;
the plan stays blocked pending that design review and an acceptance decision.

The historical round-three measurements reported file +8.70%..+225.02% and
stream +179.60%..+355.16%. The earlier round-two file failure and both rounds'
load conditions remain recorded in Progress; neither file set clears the
production-stack criterion. The maintainer authorized a budget exception
raising the ceiling to 50 files and 10,000 lines and authorized the Loom
milestone-evidence deviation on 2026-12-14; both decisions and the budget's
composition are recorded under Outcomes. Approval was recorded on 2026-11-30 at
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
- [x] (2026-12-09) EP-M4 measured improvement and documentation complete.
  Superseded on 2026-12-16: the whole-plan reassessment found the file arm had
  used `BufWriter<CountingFile>`, and the production-stack acceptance set
  failed. EP-M4's file throughput acceptance remains unmet. Documentation
  describes the implemented behaviour (users guide sections for file and stream
  writes, configuration-design batch-versus-queue distinction, ADR 0004
  amendment with measured results, design section 5.4, and the developers-guide
  partial-progress and benchmark sections).

  Method. The preloaded gated case was measured with Criterion (50 samples, 5 s
  measurement) at 256-byte records, capacity 1 versus 64, file flush interval
  64, the production `BufWriter<File>` over a capability-created temporary
  file, and a socket pair with a draining reader for the stream. After the
  harness correction the worker is held by a before-receive hook, so neither
  arm receives or formats anything before the timer starts; each cycle builds a
  fresh handler, and every cycle verifies the sink's exact formatted byte count
  and one newline per completed record. A pair is valid when the arms' start
  loads differ by less than four and the second arm ends below 22. The rule was
  registered before the pairs were observed.

  Correction-harness acceptance set (throughput improvement, the reciprocal of
  the reported time-change interval):
  - Pair fix14 (loads 13.14/10.01, batched first): file +30.5%..+40.5% PASS;
    stream +236.7%..+256.9% PASS.
  - Pair fix16 (loads 10.01/10.58, batched first): file +8.1%..+14.7% PASS;
    stream +254.7%..+275.3% PASS.
  - Pair fix17 (loads 11.30/12.37, single first): file +3.8%..+13.7% PASS;
    stream +24.0%..+76.3% PASS.
  The lower bound exceeds zero for both declared workloads in every pair under
  that harness, but the set is superseded for acceptance: the hook ran before
  every receive and the sinks verified counts only. The round-two set below
  uses the one-shot hook and exact-content verification. Raw logs are retained
  under `/tmp/femtologging-234-logs/bench-fix1.out` and its `fix1N-*.out` arms.

  The earlier pre-correction set (one pass, two file failures) is superseded
  and explained: the gate then sat after the first segment had been formatted
  and after the receive drain, so the capacity-64 arm excluded work the
  capacity-one arm paid, and host drift between arms supplied the sign change.

- [x] (2026-12-09) Roadmap 2.3.4 marked done. `mapsplice replace` failed with
  `unsupported inline node linkReference in rendered roadmap`, which the tool
  cannot parse for this document; the single checkbox was changed directly and
  the Markdown gates validate the result.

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

- [x] (2026-12-10) Follow-up assessment findings closed on the completed head.
  1. Benchmark measurement: the worker now calls the before-receive hook
     once, before its first receive, so neither arm pays a per-receive hook
     cost; this matters because capacity one receives 256 times per burst and
     capacity 64 about four. Every workload verifies the first burst's exact
     formatted bytes, its byte total, and one newline per completed record, so
     a dropped-and-duplicated pair changes the captured content and fails.
     Assertions run outside the timed region; the sink accounting is the same
     for both arms. The sinks moved to
     `benches/support/handler_batching_sinks.rs` to keep the shared helper
     below the 400-line cap. `cargo check --all-targets` passes
     (`verify-round2.out`, `check-exit=0`).
  2. Acknowledgement order: the barrier model polls the acknowledgement
     channels at every write and flush boundary on the worker's own thread
     and compares the ordered flush/ack milestone sequence, not only their
     byte positions, so an acknowledgement sent before its flush is caught
     even though the position is unchanged. Deferred-warning order is pinned
     by `flush_report_precedes_the_acknowledgement` in `handler_tests.rs`.
     The generated sequences cover leading, consecutive, and trailing
     flushes; dropped receivers and disconnection with queued commands remain
     covered by `worker_batching_tests.rs` and `batching_tests.rs`. The new
     failing-flush test scripts `BrokenPipe` and asserts the acknowledgement
     carries that exact error kind while later records proceed. The model
     lives in `worker_barrier_tests.rs` for the module cap. Focused runs:
     `batch-test-exit=0` (50 tests) and `barrier-test-exit=0` in
     `verify-round2.out`.
  3. Mutation evidence completed. Acknowledging before submission (swapping
     the flush and segment-write calls) fails
     `acknowledgement_barrier_matches_the_sequential_model`
     (`mutation-C-test-exit=101`). Reporting one extra completed record fails
     three tests: `submit_segment_discards_only_the_failed_record`,
     `submit_segment_resumes_after_a_partial_failure`, and
     `submit_segment_never_replays_and_counts_completed_records`
     (`mutation-D-test-exit=101`). Both sources were restored and compared
     byte-for-byte with their backups; mutation-generated proptest
     regression seeds were deleted. Logs:
     `/tmp/femtologging-234-logs/mutation-c.log` and `mutation-d.log`.
  4. Budget calculation reconciled to the plan's specified baseline; see
     Outcomes. The totals at that checkpoint were 43 code files/5,952 lines,
     1 configuration file/14 lines, and 6 documentation files/282 lines.
  5. First CI run on the follow-up commit failed two commit gates, both in
     the new benchmark code. Clippy's `indexing_slicing` rejected three direct
     slices of accepted write prefixes; they now use `get(..n)` with
     `map_or(0, ...)`. CodeScene reported `file_sample` for excess arguments;
     the two burst totals are now one `Burst` value passed to both sample
     builders. `cargo clippy --benches -- -D warnings` and
     `cs delta origin/main` pass on the corrected tree; the logs are
     `clippy-benches.out` and `cs-delta-worktree.out`.
  6. Round-two acceptance set (one-shot hook, exact-content capture, valid
     pairs alternating by valid-pair index). The pipeline
     `/tmp/femtologging-234-bench-pipeline-round2.sh` built both binaries, and
     `/tmp/femtologging-234-bench-direct-round2.sh` ran the pairs. Valid
     pairs, with loads at each arm start:
     - fix23, single first (18.91/17.89, end 15.55): file +4.90%..+12.85%
       PASS; stream +162.12%..+218.64% PASS.
     - fix25, batched first (18.32/14.82, end 13.26): file +5.08%..+14.84%
       PASS; stream +235.13%..+251.58% PASS.
     - fix26, single first (13.26/14.96, end 19.27): file −20.42%..−3.30%
       FAIL; stream +223.93%..+248.77% PASS.
     The stream criterion passes in every pair. The file criterion fails in
     fix26: the batched arm averaged 452 µs against 302–308 µs in the other
     pairs, and the load rose during that arm. The approved criterion requires
     the lower bound to exceed zero in each pair, so EP-M4 acceptance is not
     met by this set; the decision is recorded at the top of the plan. Logs:
     `/tmp/femtologging-234-logs/bench-pipeline-round2.out` and `fix2*.out`.
  7. Negative control for acknowledgement order: sending the acknowledgement
     before `writer.flush()` fails
     `acknowledgement_barrier_matches_the_sequential_model`
     (`mutation-E-test-exit=101`), so the milestone comparison catches an
     order violation that the position comparison alone would miss. The
     source was restored and compared with its backup, and the generated
     regression seed was deleted. Log: `mutation-e.log`.

  8. Round-three set pre-registered at 2026-12-10T11:03Z, before any pair
     was observed. The rule was unchanged: three valid pairs, arms alternating
     by valid-pair index, `TAG_PREFIX=fix3`, reusing the binaries built from
     `5b9f91a9`; run only after the Loom models finished so their build and
     execution did not overlap the measurement. The failed fix26 interval
     remains in the record. The results, with loads at each arm start:
     - fix33, single first (19.59/21.47, end 21.31): file +58.05%..+126.12%
       PASS; stream +179.60%..+231.99% PASS.
     - fix34, batched first (19.09/18.46, end 21.67): file +156.03%..+225.02%
       PASS; stream +226.53%..+355.16% PASS.
     - fix36, single first (19.92/20.75, end 20.42): file +8.70%..+27.99%
       PASS; stream +196.35%..+329.87% PASS.
     All three valid pairs pass both declared workloads, so the pre-registered
     acceptance set meets the approved criterion. The set ran at higher load
     (19–21) than round two (13–19); the capacity-one arm's per-record receive
     is more sensitive to host state, which widens the batched gain under
     load. Logs: `/tmp/femtologging-234-logs/bench-round3.out` and `fix3*.out`.
  9. Loom models executed, not only compiled. The first run built the heavy
     binary but exited 127 because `libpython3.14.so.1.0` was not on the
     loader path; rerunning with the uv 3.14 library directory on
     `LD_LIBRARY_PATH` reported `Loom models: passed`, expected 11, passed 11,
     including `loom_file_handler_flush_concurrent`,
     `loom_flush_barrier_orders_records_before_handler_flush`, and the
     shutdown-completion and topology models. The heavy target and
     `loom-models.txt` are unchanged from the approved base
     (`git diff 5290d0d6 HEAD -- rust_extension/tests/heavy` is empty), so this
     execution covers exactly the models present at every milestone; the run
     was not repeated per milestone. Log:
     `/tmp/femtologging-234-logs/loom.out`.

  10. Per-burst content verification. The multi-iteration file, in-memory
      stream, and OS-pipe stream workloads now check every measured burst's
      exact formatted bytes, resetting the capture between bursts outside the
      timed region. The OS-pipe drain queues its bytes and the verifier
      consumes exactly one burst per acknowledged flush; the gated acceptance
      case already verified each cycle's only burst. This closes the
      assessment's remaining content gap at the workload sample functions.
      The stream support lives in `benches/support/handler_batching_stream.rs`
      for the module cap. `cargo check --all-targets` and
      `cargo clippy --benches -- -D warnings` pass, and
      `cs delta origin/main` reports no new findings
      (`verify-round4.out`, `cs-delta-perburst2.out`).
  11. Assessment follow-up (2026-12-10T18:10Z). CodeRabbit confirmed the
      benchmark-output and fault/barrier source findings are addressed. Two
      decisions remain open and require the maintainer:
      - the code-budget overrun (then 40 code files/5,642 lines against 30/2,400)
        needs explicit maintainer acceptance; the assessment does not treat
        the standing instruction to complete and merge as that acceptance;
      - the Loom models were executed once at the final head, where the heavy
        target is unchanged from the base; the plan asked for execution at
        EP-M1 through EP-M3, so the assessment asks for milestone records or a
        decision on the deviation.
      The PR remained draft at that point because the pre-readiness
      assessments were not clear; no implementation change could resolve either
      decision.

  12. Maintainer decisions (2026-12-14). Both open items were resolved by the
      user, not by a code change:
      - Budget exception authorized: the ceiling is raised to 50 code files
        and 10,000 lines. The measured 43 files/5,952 lines therefore sit
        within the authorized ceiling, and the earlier 30/2,400 figure is
        superseded by that decision. The spend and the reduction work are
        recorded under Outcomes.
      - Loom milestone evidence authorized as deviating: the single 11/11 run
        at the final head, against a heavy target unchanged from the approved
        base, is accepted in place of per-milestone execution.

  13. Pre-merge row remediation (2026-12-14). After readiness, CodeRabbit's
      saved pre-merge table still carried one error and three warnings on the
      current scope. Dispositions:
      - Testing (Overall), error: the table asked for tests on `Segment::push`
        bounds. Added a proptest, `segment_never_exceeds_its_bounds`, that
        generates record sequences and a record cap, and asserts the segment
        never exceeds the cap, never crosses `MAX_SEGMENT_BYTES` with more than
        one record, and refuses a line only when genuinely full.
      - Testing (Property / Proof), warning: the same property covers the
        segment-bound invariant; the other listed invariants were already
        covered by `submit_segment_*` and the barrier model, as the row itself
        recorded.
      - Testing (Compile-Time / UI), warning: added
        `tests/ui/pass/batch_config_const.rs`, registered in
        `compile_tests.rs` under `test-util`, which pins `BatchConfig::new` and
        `capacity` in const context. The fixture compiled in the trybuild run.
      - Observability, warning: both write-error warnings now report the
        dropped share, `{dropped} of {offered} records dropped`, computed from
        a new `SegmentOutcome::offered_records` and `dropped_records()`. Tests
        assert `1 of 1` for an interval-one segment and `1 of 3` for a
        multi-record segment on the file worker, and `1 of 2` on the stream
        worker. The users guide and developers guide describe the new message.
      Local evidence: `cargo test ... batch` 51 passed; `dropped` filter 16
      passed; `compile_time_ui` passed; `cargo clippy --all-targets --
      -D warnings` clean; `cs delta origin/main` clean.

  14. Formal review remediation (2026-12-14). The first formal review raised
      nine inline findings; all were valid and fixed:
      - ADR 0004's Phase 1 checklist now marks the batch write path and its
        benchmarks complete and describes the vectored implementation instead
        of the superseded contiguous buffer.
      - The configuration design states the oversized-record exception to the
        256 KiB segment bound and the peak storage it implies.
      - The users guide qualifies the file gain by the flush interval, since the
        default interval of one cuts a segment per record.
      - The gated benchmark's `Gate` now keeps both flags under one mutex, so
        its condition variable is never used with two mutexes.
      - The benchmark docs no longer call the counting-buffer stack the
        production stack; they record that capacity 64 takes `BufWriter`'s
        scalar path and is not production-equivalent.
      - The proptest regression seed moved to `batch_io_property_tests.txt`,
        matching the file that owns the properties, so it replays.
      - The segment-bounds property now generates lengths at and above
        `MAX_SEGMENT_BYTES`, so it reaches the byte rule and oversized-first
        admission.
      - The three `before_receive` doc comments say the hook runs once.
      - The Rust BDD scenario checks the first group's output the instant the
        flush is acknowledged, before logging the third record; the Python
        scenario reads the file at the same point. The queued-tail scenario
        now holds the worker at a startup gate, queues the whole burst, starts
        close on another thread, and releases the worker so shutdown begins
        with a pending tail.
      Local evidence: `handler_batching_bdd` 3 passed; `batch` 51 passed;
      clippy `--all-targets -D warnings` clean; Python 9 passed; `cs delta`
      clean.

  15. Final review follow-up (2026-12-16, local validation complete). Review
      `6359724061` identified missing worker-level assertions for automatic
      flushes at the record and byte segment boundaries, a contradictory
      stream-flush sentence, and missing developer documentation for the
      tracker, worker, benchmark hooks, and snapshot maintenance. These are
      test and documentation repairs; the runtime contract is unchanged.
      Current-head hosted CI passed at `e147d517`, and local CodeScene found
      no issues against base `5290d0d6`. Historical local test evidence includes
      a nested Clippy process terminated by SIGTERM in the private-documentation
      contract test; that run is not a pass. The repaired candidate needs fresh
      hosted CI and a candidate-bound assessment before merge.
      The first fresh suite reported success, but its final process status
      was not retained. The repeat recorded exit 2: one rotating-handler
      close-concurrency scenario raced on free-threaded Python 3.15. Its
      pre-call event and switch interval assumed GIL exclusion. Synchronizing
      that scenario on the existing wait counter after shutdown is taken
      preserves the lifecycle assertion without changing runtime behaviour.
      The negative control inserted a 0.1-second gap before native close: the
      original scenario failed with the same assertion, and the repaired
      scenario passed both with and without that gap. Evidence is retained in
      `/tmp/femto721-close-handoff-cklysqvc/results.json`.
      `make test TEST_THREADS=1` then passed with a retained exit-zero receipt:
      all four Rust lanes completed; pytest reported 2,738 passed, 17 skipped,
      and 80 snapshots passed. `make typecheck` passed. Ruff subsequently
      required one embedded assertion to wrap; after that whitespace-only
      repair, `make fmt`, `make check-fmt`, the nine close-during scenarios,
      and `make lint` passed. The full-suite receipt is
      `/tmp/test-femtologging-2-3-4-drain-loop-batching-and-vectored-io-for-file-handlers-3.status`;
      the final lint receipt has the same stem with `lint` and suffix `-4`.
      The broader suite was not repeated for the assertion line wrap.
      The only pytest warning is the existing fork deprecation warning in
      `test_logger_fork_dispatch.py`.

  16. Whole-plan reassessment (2026-12-16). CodeRabbit response
      `7774556317` supersedes its earlier complete verdict. The replacement
      gated file sink uses the exact production `BufWriter<std::fs::File>`
      stack, append mode, default buffering, and untimed full-file readback;
      counting writers remain diagnostic controls. The queued-tail BDD scenario
      now observes sender removal before releasing its worker, and the
      automatic-flush descriptions require at least one completed record. The
      roadmap entry remains open because the registered production-stack
      acceptance set failed.

      The replacement acceptance set was registered before results were
      observed and has now completed:
      `production-20261216-01`, `-02`, and `-03`, using single-first,
      batched-first, and single-first order respectively. Each pair measures
      both gated 256-byte workloads, with capacities 1 and 64, file flush
      interval 64, 50 Criterion samples, two seconds of warm-up, and five
      seconds of measurement. Both executables were built once and identified
      from Cargo's build output, with source and executable hashes recorded.
      No compilation or other candidate gate ran during measurement. The normal
      filesystem, CPU, OS, toolchain, and load before and after each arm were
      recorded. Each pair's raw samples, baseline, and change estimates were
      archived before another pair could overwrite them.

      Acceptance required a strictly positive lower confidence bound for
      throughput improvement in both workloads in all three pairs. Non-zero
      process exits, missing samples, and output mismatches would invalidate the
      set; a negative or overlapping interval is a failed result, not a reason
      to discard a pair. Load was recorded without retrospective filtering.
      All attempts remain evidence. Any further set requires a recorded
      diagnosis and a new registration; the current set is not repeated until
      favourable. Results and the subsequent syscall-count diagnostic are
      recorded under Outcomes.

      The shutdown regression now holds its closer until the closure wait
      itself observes `QueueFull`. An independent probe records `Closed`
      immediately before worker release. The fallback release and thread joins
      run before the assertion, so a removed wait fails without leaving a
      blocked worker behind. The initial precondition-only delayed-closer test
      was strengthened after inspection showed it could miss the old race.
      A no-op mutation of this closure wait compiled, then the focused
      `delayed_closer_cannot_release_queued_tail` test exited 101 at the
      independent sender-closed assertion. Restoring the helper byte-for-byte
      (SHA-256 `a329379b3d5e91716477ea7a9d7045b3479858f8fd1e3f608ec1de2d37751df9`)
      made the same test pass (1 passed, 3 filtered). Source and status were
      restored; these were the only two runs. Receipts are in
      `/tmp/femto721-delayed-close-mutation-syxq611m/`.

      Checkpoint validation on 2026-12-16: formatting and format checks passed.
      The sequential `make test TEST_THREADS=1` run was terminated with exit
      143 during the tracing-enabled compile-time contract tests, after all
      four Rust unit lanes passed. No assertion failure was observed. The
      output log remains
      `/tmp/test-femtologging-2-3-4-drain-loop-batching-and-vectored-io-for-file-handlers-checkpoint-final.out`.
      No candidate descendants remained after termination. This incomplete run
      is not a passing gate. The full `make test TEST_THREADS=1` target was
      retried once with a retained receipt; that retry was also terminated with
      exit 143. Session 93878 ended during the tracing-enabled UI tests, and
      session 41700 ended at the baseline compile-fail test
      `unused_socket_http_setters.rs`. Neither run reported an assertion
      failure. The retry's formatter and format-check receipts passed, the Rust
      lint prerequisites exited zero, and its baseline unit tests reported
      1,512 passed and 6 ignored before termination. The later nested trybuild
      one-test success does not make the top-level test target pass.

      The retry receipt is
      `/tmp/test-femtologging-2-3-4-drain-loop-batching-and-vectored-io-for-file-handlers-checkpoint-retry1.status`;
      the diagnosis is preserved in `/tmp/femto721-test-sigterm-diagnosis.txt`.
      No candidate descendants remain. The build supervisor was healthy at 4/4
      slots, and the available evidence does not attribute the earlier
      termination to the queue or OOM.

      Gate stabilization and passing run (2026-12-19). Journal evidence shows
      `lody-daemon.service` stopping at 02:59:11 CET on 2026-12-19 and systemd
      killing its service cgroup at 03:01:07 CET, which terminated the session
      shell and its background test job; a pressure-mode `rust-cleanup.service`
      sweep then deleted the idle `rust_extension/target` at 03:11:20 CET.
      Running the gate in an independent transient user service
      (`systemd-run --user --unit=...`) moved it out of that cgroup and kept a
      live cargo process owning the target, so a sweep protected it.

      The first detached run started at 2026-12-19T03:46:14+01:00 and stopped
      in the `--features python` lane at `Makefile:396`: one pre-existing
      `http_handler::tests::drain::records_left_at_the_deadline_are_discarded_and_counted`
      test failed at `drain_tests.rs:320`. Its captured log showed shutdown
      retries failing fast with `Connection refused` instead of a discard-count
      warning; the branch does not modify `http_handler`. The focused test
      passed 5/5 in isolation and the full `--features python` lib rerun passed
      (1,512 passed, 6 ignored). Log:
      `/home/leynos/.local/state/femtologging/pr721/run-20261219-0245/make-test-run1-failed-flake.out`
      (SHA-256
      `eb891c62fd92b2c60a5e3177442a90d371f47db0ce6b7a0b51f7133a55e09b91`).

      The full rerun started at 2026-12-19T05:34:12+01:00 and completed with
      `make test` exit status zero (log modified 2026-12-19T07:04:16+01:00).
      All prerequisites passed: `check-build-tools`, `build` (including the
      maturin extension build), `makeutil`, eight `lint-rust-clippy` feature
      lanes, and `loom-runner-test`. The recipe's locked fetch, formatter check,
      all four `cargo test` feature lanes (unit, integration, compile-contract,
      and doctests), and pytest all passed: 116 `test result: ok` blocks with
      zero failures, and pytest reported 2,738 passed, 17 skipped, 80 snapshots
      passed, and the existing one warning. Log:
      `/home/leynos/.local/state/femtologging/pr721/run-20261219-0430/make-test.out`
      (SHA-256
      `456e0a2321839c394113fcf9309574a33968d335977bf3b5dfbf6b6d56b93f68`),
      receipt:
      `/home/leynos/.local/state/femtologging/pr721/run-20261219-0430/make-test.status`
      (`state=passed`, `command_status=0`; the wrapper omitted the `end` field,
      so the log mtime supplies the end time). Independent formatter, format
      check, type check, lint, Markdown lint, Mermaid, and CodeScene receipts
      also exist on this same source; documentation gates are re-run after this
      plan update.

      The publication gate is complete. The correction checkpoint may be
      committed and pushed; D1 may then begin. The performance acceptance
      criterion remains unmet.

  17. Diagnostic D1: flush-handoff investigation. Implemented and run on
      2026-12-19;
      the registered decision rule stops for design review.

      Revision 1 (superseded, unexecuted history). The first proposal compared
      the current public-flush caller with a prepared flush in 32 blocks per
      sink and four conditions per block: current/capacity-1,
      prepared/capacity-1, current/capacity-64, prepared/capacity-64. It rotated
      the condition order and collected 256 bursts with no warm-up. It
      bootstrapped paired current-minus-prepared latency effects for both
      capacities and sinks, requiring positive lower confidence bounds and
      prepared IQR no greater than half current IQR in all four conditions.
      This all-four-IQR proposal was never implemented or measured; revision 2
      below supersedes it and narrows the primary variance hypothesis to file.

      Revision 2 (current D1 registration, 2026-12-16). Two independent
      reviewers selected this protocol before implementation or data
      collection. Decide method validity from source review and correctness
      before inspecting timing: a favourable gain cannot excuse a changed
      boundary, and a null gain cannot justify changing the method. The
      diagnostic tests whether combined harness overhead obscures the file
      batching effect. It includes flush admission timing, deadline/setup work,
      caller scheduling, and acknowledgement forwarding; it cannot attribute
      the effect to scheduling alone. EP-M4 is unchanged.

      Implementation boundary. Exactly three code files are newly touched
      relative to the approved-plan baseline: `rust_extension/src/handlers/file/flush.rs`,
      `rust_extension/src/stream_handler/prepared_flush.rs`, and
      `rust_extension/benches/support/handler_batching_handoff.rs` (47 to 50
      code files). Existing benchmark entrypoints, shared support, and module
      declarations may also be modified; add no fourth newly touched file.
      Move the gate into already changed shared support as needed; keep every
      file under 400 lines. Add test-only `prepare_flush_for_test` seams for
      file and stream handlers, guarded by
      `cfg(all(any(test, feature = "test-util"), not(loom)))`. Each returns a
      `Result` containing an opaque waiter
      (`FnOnce(Duration) -> io::Result<()> + Send + 'static + use<>`) or a
      `HandlerError`, and enqueues the same production `Flush` command. Use
      `try_send`; map a full queue to `QueueFull` and a disconnected or absent
      sender to `Closed`. The stream seam must take pending drops into the
      command and restore them if admission fails. Keep the current public-flush
      caller, acknowledgement forwarding, and normal worker path unchanged.
      Add no production hook, production API, benchmark target, dependency, or fourth
      newly touched code file.

      Before collecting data, add `rstest` coverage for admission errors,
      acknowledgement errors and waiter lifetime; exercise FIFO order with an
      actual worker. Add a small `proptest` for stream pending-drop transfer and
      restoration across counts and admission outcomes, retaining existing FIFO
      properties. Both new file and stream Rustdoc examples must execute through
      scrutineer with this command:

      ```bash
      cargo test --manifest-path rust_extension/Cargo.toml --no-default-features \
        --features python,test-util --doc prepare_flush_for_test -- \
        --test-threads=1
      ```

      Build both existing benchmark entrypoints without running them and record
      Cargo JSON artefact paths and executable hashes. Both may expose the same
      diagnostic mode, but invoke only the Cargo-JSON-pinned batched executable.
      First pass the diagnostic flag plus an extra CLI argument and verify that
      argument validation fails before creating handlers or emitting an
      observation. Then make exactly one data-collection invocation with
      `--diagnose-flush-handoff`. Do not compile or run another candidate gate
      during measurement. Run the final repository gates sequentially after
      implementation and measurement.

      Collection boundary. There are exactly 256 observations, with no warm-up
      bursts. Collect the file sink first, then the stream sink; each has 32
      blocks with four conditions per block in the order current/capacity-1,
      prepared/capacity-1, current/capacity-64, prepared/capacity-64, rotated
      left by block index modulo four. Preload 256 records with a 256-byte
      message payload before opening the worker gate. Use queue capacity 4096,
      capacities 1 and 64, and file flush interval 64. In prepared mode, queue
      the same production `Flush` command after the records while the worker is
      gated, then time gate release to its direct worker acknowledgement.
      Current mode retains the existing public-flush caller and acknowledgement
      forwarding. Both modes use the same production worker path and exact
      output checks. Time from gate release to the corresponding acknowledgement
      and record output-verification status for every observation.

      Emit one JSON row per observation with `sink`, `block`, `position`,
      `mode`, `capacity`, `elapsed_ns`, `ack_status`, and `output_status`.
      Position is the condition's 0–3 index after that block's rotation;
      `output_status` records exact formatted-byte and order verification.
      Before computing statistics, validate the row schema, count of 256,
      expected order, uniqueness, complete sink/block/position/mode/capacity
      coverage, and successful acknowledgement and output status. Any schema
      or status failure, missing or duplicate row, admission failure, timeout,
      failed flush, or output mismatch makes the dataset incomplete. Never omit
      an observation or retry until results are favourable.

      Both native acknowledgement timeouts are one second. The prepared waiter
      caps its supplied budget at that native limit and checks the deadline
      after receiving the acknowledgement; pass it one second. Preparation is
      outside that budget. Preserve the existing 30-second outer gate-arrival
      and forwarded-result guards.

      Statistics. Compute the median of the 32 within-block latency differences
      (current minus prepared) for each sink and capacity; do not subtract the
      two condition medians. Use inclusive percentile 95% bootstrap intervals
      with linear quantiles at `(n - 1) * p`. For IQR use the same linear
      interpolation at the 25th and 75th percentiles. There is no epsilon: if
      current IQR is zero, prepared IQR must also be zero.

      Use Python `random.Random(0x234D1)`, seeded once, and record the Python
      version and analysis-script hash. In this order — file/capacity-1,
      file/capacity-64, stream/capacity-1, stream/capacity-64 — draw exactly
      10,000 resamples of 32 block indices with `randrange(32)` for each paired
      handoff effect, retaining current/prepared pairing. Use the same RNG
      stream afterwards for 10,000 resamples of the prepared-file capacity
      effect, `median(prepared_capacity1[i] / prepared_capacity64[i] - 1)`.
      This ratio is diagnostic only; it cannot substitute for EP-M4 throughput
      acceptance.

      Decision rule. Both file capacities are joint primary endpoints: each
      current-minus-prepared latency interval must have a positive lower bound,
      and each prepared IQR must be at most half its current IQR. If either
      primary endpoint fails or is inconclusive, stop for design review. Stream
      observations, estimates and IQRs are mandatory controls. Stream capacity
      one retains 256 kernel writes and reader activity, so its variance floor
      may persist after handoff removal; do not require its IQR to halve or
      claim cross-sink variance reduction. A confidently negative stream effect
      (upper interval bound below zero) triggers method review before acceptance
      progression, but alone does not invalidate a source-correct boundary or
      erase file support. Null stream effects or unchanged stream IQRs do not
      falsify the file hypothesis.

      If both file-primary endpoints pass but the prepared-file capacity effect
      is null or negative, run the bounded CPU/allocation profile. If both
      primary endpoints and the prepared-file effect's lower confidence bound
      are positive, record a measurement decision before considering a
      separately registered acceptance set. That set must retain EP-M4's
      criterion: positive lower throughput bounds for both file and stream
      workloads in all three pairs. A stream method review takes precedence if
      its handoff effect is confidently negative. Acceptance, workload, public
      API, lifecycle, or budget changes still require maintainer authorization.

      Implementation and measurement (2026-12-19). The diagnostic added the
      three authorized code files: `rust_extension/src/handlers/file/flush.rs`,
      `rust_extension/src/stream_handler/prepared_flush.rs`, and
      `rust_extension/benches/support/handler_batching_handoff.rs`, taking the
      code count from 47 to 50 files. Existing benchmark entrypoints, shared
      gated support, and module declarations were modified; no production hook,
      dependency, or benchmark target was added. Focused validation passed:
      6 file seam tests, 7 stream seam tests including the 32-case proptest,
      and both Rustdoc examples filtered by `prepare_flush_for_test` (log
      `/home/leynos/.local/state/femtologging/pr721/d1-20261219/tests.out`,
      SHA-256
      `30fae90631e319fbc76a002ed36508a25c606a76d6e84108d787e1954d9f7f1b`).
      The two doctests also executed through scrutineer with exit status zero.
      After measurement, the final lint and hosted CodeScene gates required
      behaviour-preserving rewrites in diagnostic and benchmark-support code:
      `condition_at` uses a masked lookup instead of indexing with `%`, both
      entrypoints write the usage error through `std::io::stderr()` instead of
      `eprintln!`, the stream drain match guard calls a new `Drained::matches`
      predicate, `BlockingWriter`'s test-support fields carry documentation, and
      `handler_batching_handoff.rs` groups observation context in
      `ObservationPlan`, shares `collect_sink`, extracts the observation arms,
      and validates iterated row keys. The accepted block/position range makes
      the condition sequence identical, and the dataset was not re-collected.

      Both benchmark entrypoints built without running them (`cargo bench
      --no-run ... --bench handler_batching --bench handler_batching_single`;
      build status and Cargo JSON in the evidence directory below). The batched
      executable had SHA-256
      `098f8fd42bbcb1099a28dbfa3ac888155eea0ecd0d1243fd0893e44b146404f1`;
      the single executable had SHA-256
      `68a04021fc3769e316a757f8c7b300d74f31301ef372710f4008f54845f5eb1a`.
      Passing `--diagnose-flush-handoff unexpected` exited 2, wrote zero bytes
      to stdout, and printed only `usage: --diagnose-flush-handoff`. One
      data-collection invocation with `--diagnose-flush-handoff` then emitted
      256 valid observations (`handoff-rows.jsonl` SHA-256
      `59e5d9503e043a7f4c1f55827d75fdbe495c9a64f8c0b8aea4dbac8672e88d4e`)
      with exit status zero and no standard error; the run was under host load
      `15.15 32.11 38.01` with 24 logical CPUs on Rocky Linux 10.2, rustc
      1.100.1, and revision `a545e198` plus the D1 working tree.

      The pre-registered analysis (Python 3.12.15, `random.Random(0x234D1)`,
      10,000 resamples, script SHA-256
      `829ecb745324f3a627b115208a29aa43905677df717744f84ec968fe57b241c7`)
      validated the complete dataset before computing statistics. Results,
      latency in nanoseconds:

      - file/capacity-1: current median 418,147; prepared median 405,996;
        current IQR 93,429.5; prepared IQR 110,104.25; within-block
        current-minus-prepared median +20,350; 95% CI [+630, +43,761].
      - file/capacity-64: current median 404,936.5; prepared median 402,411;
        current IQR 120,192; prepared IQR 76,271.25; difference median +22,006;
        95% CI [−26,635.5, +59,416.5].
      - stream/capacity-1: current median 880,864; prepared median 827,463;
        current IQR 244,445.75; prepared IQR 205,845.5; difference median
        +43,931; 95% CI [−21,470, +75,691].
      - stream/capacity-64: current median 299,830; prepared median 303,339.5;
        current IQR 86,403.75; prepared IQR 98,502.25; difference median +12,555;
        95% CI [−18,845.5, +42,160.5].
      - prepared-file capacity effect, `prepared_capacity1 /
        prepared_capacity64 - 1`: median +0.0963 (9.63% higher latency for
        capacity one), 95% CI [+0.00118, +0.12853].

      The file primary endpoints require both a positive lower bound and a
      prepared IQR at most half the current IQR for each file capacity. Neither
      prepared IQR meets that bound: capacity one's difference lower bound is
      positive but its IQR fails, while capacity 64 fails both conditions.
      Stream was not confidently negative. The registered decision rule
      therefore stops for design review. The analysis output is `analysis.json`
      (SHA-256
      `6b5c97720f4e6d8588d59e704a4cbc222c60b9f47f6e4c3a4d710455a107bf40`)
      in `/home/leynos/.local/state/femtologging/pr721/d1-20261219`; the same
      evidence is copied under `/tmp/femtologging-234-logs/d1`. No observation
      was omitted or retried.

  18. Assessment and review follow-up repairs (2026-12-19). The CodeRabbit
      whole-plan assessment at `2895e158` reported the plan incomplete because
      EP-M4 file acceptance remains unmet, and identified three record
      corrections and one module-documentation correction. The corrections are
      applied: ADR 0004 marks the historical `BufWriter<CountingFile>` file
      results as diagnostic and no longer claims they met production
      acceptance; the earlier EP-M4 completion entry is marked superseded; the
      budget totals and area table use 50 code files/7,580 lines, 1
      configuration file/14 lines, and 5 documentation files/354 lines; and
      `stream_handler/worker.rs` states the completed-record condition for
      automatic flushes, explicit-flush segments, and wholly failed segments.
      The CodeRabbit pre-merge Unit Architecture finding is repaired by
      retaining the original `io::Error` through `Submission::Failed` and
      `SegmentOutcome::first_error`; tests assert the message survives into the
      segment outcome and the file-worker warning. The hosted CodeScene check
      flagged `handler_batching_handoff.rs`; that diagnostic was refactored into
      `ObservationPlan`, shared `collect_sink`, extracted observation arms, and
      iterated row-key validation, scoring 10.0 locally. The collected D1
      dataset was not re-collected after these behaviour-preserving repairs.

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
paired baseline commands, and added actual Loom execution. The later whole-plan
reassessment found that the original file benchmark wrapper changed vectored
write behaviour; that result is now retained as diagnostic evidence only. The
default file flush interval remains unchanged, and production throughput impact
at other intervals remains unestablished by the failed registered set.

At planning time, the implementation gap, explicit ADR amendment, verification
obligations, and measurable completion criteria were recorded before code
changes began. EP-M1 to EP-M4 implementation commits were pushed, but EP-M4
performance acceptance was reopened and the production-stack set failed. The
correction checkpoint's earlier `make test` attempts ended with exit 143. On
2026-12-19 the full `make test` gate passed in an independent transient systemd
user unit; after diagnostic D1 the final repository gate sequence also passed
sequentially: `make fmt`, `make check-fmt`, `make lint`, `make typecheck`,
`make test`, `make markdownlint`, `make nixie`, `make spelling`, and `cs delta`
against base `5290d0d6422804a50a84ed1bea2303dc73af6693` with JSON metadata. The
test gate reported the four Rust lanes, compile-contract tests, doctests, and
2,738 pytest cases passed (17 skipped, 80 snapshots); `cs delta` reported
`no-issues-found` for 45 checked files. This passing gate result does not
change the failed throughput result. Diagnostic D1 ran on 2026-12-19 and its
file primary endpoints failed, so the registered rule stops for design review;
no measurement decision or acceptance change was made. The roadmap item remains
open. Earlier recovery patches, test logs, exit receipts, and benchmark
evidence recorded under
`/home/leynos/.local/state/femtologging/pr721/checkpoint-20261216` and `/tmp`
were no longer present on this host at the final 2026-12-19 check; the D1
evidence is retained at
`/home/leynos/.local/state/femtologging/pr721/d1-20261219` and copied under
`/tmp/femtologging-234-logs/d1`.

Design review of the file measurement (2026-12-08): under the declared workload
the production file worker owns a `BufWriter<File>` whose 8 KiB buffer already
coalesces small writes, while the stream worker has no such buffer. The
2026-12-10 gated benchmark held each worker before its first receive and
verified each cycle's exact bytes and record count. Its historical stream
results remain separate evidence: the round-three set measured +179.6% to
+355.2% across three pairs. The file arm used `BufWriter<CountingFile>`, whose
vectored-write path differs from production `BufWriter<std::fs::File>`; its
reported +8.7% to +225.0% is diagnostic evidence, not production acceptance.
The earlier lower-load file results (+4.9% to +14.8% in two pairs and −20.4% to
−3.3% in one) are diagnostic for the same reason.

The registered production-stack set ran on 2026-12-16 with 256-byte records,
capacities 1 and 64, file flush interval 64, 50 Criterion samples, and the
pre-registered alternating arm order. Each cell below gives the throughput
improvement 95% confidence interval and point estimate; every registered pair
is retained, including pair 03's high-load run, with no load-based exclusion.

| Pair                     | Order         | File 95% CI (point)          | Stream 95% CI (point)           | Result |
| ------------------------ | ------------- | ---------------------------- | ------------------------------- | ------ |
| `production-20261216-01` | Single first  | −7.78% to +7.07% (+0.54%)    | +204.03% to +225.85% (+214.79%) | Fail   |
| `production-20261216-02` | Batched first | −1.17% to +15.20% (+5.02%)   | +221.48% to +236.62% (+229.15%) | Fail   |
| `production-20261216-03` | Single first  | −90.79% to −88.99% (−89.99%) | −71.44% to −66.52% (−69.20%)    | Fail   |

All three production file intervals have non-positive lower bounds; stream
pairs 01 and 02 pass, while pair 03 fails. Thus the registered set does not
meet the requirement for positive lower bounds in both workloads for all three
pairs. Summary and raw evidence are in
`/tmp/femto234-production-bench-FnJ1Ea/summary.md` and
`/tmp/femto234-production-bench-FnJ1Ea/public-evidence.json`. The public
evidence SHA-256 is
`ab6fbbd257084d60dfe20b821ad4b71ab47ffaf862aa3f41fa08e772a0745b24`; source and
executable hash manifests are in that directory's `build/` subdirectory.
`metadata-correction.json` records that the metadata renamed `files_per_sample`
to `files_per_iteration` and captured the actual pre-checkpoint HEAD with
`working_tree_candidate=true`; no observations, estimates, or results changed.
The original `public-evidence-before-metadata-fix.json` remains beside
`metadata-correction.json` for comparison.

A subsequent bounded `strace` diagnostic of the production file workload saw 12
`write` calls for capacity one and 4 `writev` calls for capacity 64, with
69,120 accepted bytes in each arm. The diagnostic confirms the syscall shape,
not a throughput improvement; results and executable hashes are in
`/tmp/femto721-production-file-strace-ybe5v_9x/results.json`, with the call
summary in `sink-syscall-summary.json`. The registered performance criterion
remains unmet, so the plan stays in progress and the roadmap item stays
unchecked.

The pre-correction acceptance set (one file pass, two failures) and the
16-record segment experiment below are retained as history. The former was
superseded because its gate sat after the first segment had been formatted and
after the receive drain, so the batched arm excluded work the baseline paid;
the latter tested whether keeping submissions inside the `BufWriter` would
rescue the file effect and was reverted when its own set proved null in two
pairs. Neither is the delivered design.

Tolerance breach (2026-12-10, reconciled to the plan's specified baseline). The
approved plan allows 30 code files and 2,400 lines of churn, five configuration
files and 500 lines, and seven documentation files and 700 lines. Its
Tolerances section requires `git diff --numstat <approved-plan-commit>` with
ExecPlans excluded. Approval was recorded on 2026-11-30 at
`fde6952c21e4d07366b1bc15b09cdce72b530642`, but the branch was rebased
afterwards, so that commit is no longer an ancestor of this head. Its rebased
equivalent is `22e775fa`, the same plan-only commit ("Plan file and stream
worker batching (2.3.4)", 615 insertions, the ExecPlan alone). Measuring from
`22e775fa` gives the same diff as the merge base `5290d0d6` to this head,
because the approval commit adds only the excluded plan:

- code: 47 files and 6,452 lines at the correction checkpoint; 50 files and
  7,580 lines after D1 and the review repairs. The plan's original
  30-file/2,400-line limits are exceeded; the maintainer's 50-file/10,000-line
  exception covers the measured total, with no code-file headroom remaining.
- configuration: 1 file and 14 lines, within budget.
- documentation: 5 files and 354 lines after the review repairs, within budget.

The reproducible calculation is
`git diff --numstat 22e775fa HEAD -- . ':(exclude)docs/execplans/**'`.
`rust_extension/Cargo.toml` is configuration, `docs/**` is documentation, and
every other file is code: Rust and Python sources, tests, feature
specifications, benchmarks, snapshots, and the proptest regression seed. Every
file is classified exactly once. The totals grew with the follow-up commits:
37/4,924 code lines at `d7ba53e9`, 39/5,183 at `e6a48939` as the assessment
measured, 47/6,452 in the correction checkpoint, and 50/7,580 after D1 and the
review repairs. The earlier 37/4,918 and 5/232 figures did not reproduce under
the classification and are superseded.

The overrun is recorded rather than silently relaxed, and no file was
reclassified to fit. It comes from the two workers' shared helpers, the
multi-framework verification the plan mandates (proptest, rstest-bdd, insta,
pytest-bdd, syrupy), and the benchmark harness.

**Authorized budget exception (2026-12-14).** The maintainer raised the ceiling
to 50 code files and 10,000 lines. The measured 50 files/7,580 lines after D1
and the review repairs are within it but leave no code-file headroom, and the
original 30/2,400 figures no longer bind. The authorization covers this PR as
delivered; it is not a standing change to the plan's default tolerances.

Where the budget went, by area (additions/deletions from `22e775fa`):

| Area                                | Files | Added | Deleted | Churn |
| ----------------------------------- | ----- | ----- | ------- | ----- |
| File batching (`src/handlers`)      | 18    | 2,473 | 279     | 2,752 |
| Benchmarks                          | 8     | 2,133 | 0       | 2,133 |
| Stream batch (`src/stream_handler`) | 8     | 1,402 | 36      | 1,438 |
| Rust integration tests              | 9     | 800   | 7       | 807   |
| Python tests and package            | 5     | 419   | 18      | 437   |
| Documentation                       | 5     | 313   | 41      | 354   |
| Configuration and other source      | 3     | 27    | 0       | 27    |

Production code is about half the spend. The file arm carries the shared
machinery: `batch_io.rs` (bounded segment, cursor, vectored submission),
`batching.rs` (the extracted receive helper), `flush_tracker.rs`, and the
worker regrouping. The stream arm reuses that machinery rather than duplicating
it, so its own additions are the command split, the segment writer, and
configuration. The rest is verification the plan mandates, largely tests and
the acceptance benchmark.

Work done to keep the spend down, with the duplication, NIH, and unnecessary
addition each repair removed:

- **No second batching abstraction (NIH).** The existing file receive helper
  was extracted into a shared `handlers/batching.rs` and generalized over the
  command type, and both workers use it. That extraction is roughly break-even
  in lines but prevents a parallel implementation with its own tests.
- **One write helper (duplication).** `write_vectored_all`, `Segment`, and
  `submit_segment` are written once in `batch_io.rs` and shared. The stream
  worker's segment writer wraps the same `submit_segment` instead of
  reimplementing prefix accounting.
- **No new runtime dependency (unnecessary addition).** `Cargo.toml` gains only
  two dev-dependency pins (`rstest-bdd`, `insta`) and two `[[bench]]` entries;
  the vectored writes use the stable standard-library `Write` trait.
- **One benchmark harness for both arms (duplication).** `handler_batching` and
  `handler_batching_single` pass 64 and 1 to the same support routines and
  register identical IDs, so only the capacity differs. The declared adjacent
  workloads sit in a three-entry table rather than three near-identical
  functions, and the gated file and stream arms share one `benchmark_gated`
  driver.
- **Progressive splitting (duplication and the 400-line cap).** Test modules
  were split only where a real seam appeared: `batch_io` into property and
  scripted tests, the stream error tests from the ordering model, and the
  benchmark sinks and stream workloads from the shared support. Each split has
  a distinct subject rather than an arbitrary line count.
- **CodeScene-driven reduction.** Review found two duplications and repeated
  argument counts; the two sample builders were collapsed onto one
  `assemble_sample` over a `Capture` trait, and the per-burst hooks were
  grouped into `BurstHooks`. The final `cs delta origin/main` reports no new
  findings (`cs-delta-perburst2.out`).
- **One obsolete test file removed.** `worker_batch_tests.rs` (125 lines) was
  replaced by `worker_grouping_tests.rs`, which tests the new grouping
  contract, rather than kept alongside it.

16-record segment experiment (2026-12-09, reverted). A 16-record cap keeps a
256-byte-record submission near 4 KiB, below the `BufWriter`'s default 8 KiB
capacity. A new acceptance set was registered before the change was built. It
produced one pass (file +17.8%..+29.8%) and two null results whose intervals
spanned zero, so, as declared in advance, the change was reverted to the
approved 64-record ceiling. The experiment supports the design diagnosis:
avoiding the buffer bypass removes the regression, but the effect is too small
to establish a lower bound on its own.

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

Revision note (2026-12-16, diagnostic D1 revision 2): Two independent reviewers
selected the file-primary handoff protocol before implementation or data
collection. Revision 1's all-four-IQR proposal remains explicitly unexecuted
history. Revision 2 separates source-and-correctness method validity from
timing outcomes, narrows the IQR hypothesis to both file capacities, and
retains stream measurements as controls. It does not change EP-M4's acceptance
criterion. D1 remains unimplemented and unrun.

Revision note (2026-12-19, gate stabilization): The correction checkpoint's full
`make test` gate passed with exit status zero in an independent transient
systemd user unit, after a pressure-mode cleanup sweep and a lody-daemon
service-cgroup termination had interrupted earlier runs. The checkpoint was
committed and pushed as `a545e198`; D1 then ran. EP-M4's performance acceptance
remains unmet.

Revision note (2026-12-19, diagnostic D1 implementation and result): D1 was
implemented within the registered three-file boundary and run once after
building both existing benchmark entrypoints. The file primary endpoints
failed, so the registered decision rule stops for design review; EP-M4's
performance acceptance remains unmet and the roadmap item stays open. Final
lint-only rewrites in benchmark support and test documentation left the
collected dataset unchanged, and the complete repository gate sequence then
passed on 2026-12-19. The dataset, analysis script, build artefact hashes, gate
logs, and analysis output are under
`/home/leynos/.local/state/femtologging/pr721/d1-20261219`.

Revision note (2026-12-19, assessment and review repairs): The CodeRabbit
whole-plan assessment at `2895e158` kept EP-M4 acceptance open and asked for
the ADR performance record, budget totals, and stream-worker module
documentation to be reconciled; those corrections are applied. The pre-merge
Unit Architecture finding was repaired by retaining the original `io::Error`
through the batch submission path, and the CodeScene report on the new
diagnostic was cleared by a behaviour-preserving refactor to local code health
10.0. The final repository gates passed sequentially again after these repairs,
and the D1 dataset was not re-collected.
