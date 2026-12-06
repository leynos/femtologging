# Architectural decision record (ADR) 0007: bounded logger cardinality and shared dispatch

## Status

Accepted — 2026-10-16: bound logger names, cap the registry, and replace the
one-worker-thread-per-logger model with a fixed pool of shared dispatch shards.

## Date

2026-10-16

## Context and problem statement

Three properties of the logger combined into one resource-amplification defect,
reported as issue #432 and consolidating the findings `892a59c0` (unbounded
creation through the convenience `name=` route), `a25c11d3` (thread-per-logger
denial of service), `b721c5d5` (unbounded registry retention) and `193b1941`
(control-character injection through logger names).

**The registry retained every name it was ever asked for.** The process-global
manager held a `HashMap<String, Py<FemtoLogger>>` and inserted on every
`get_logger(name)` miss, evicting nothing until `reset_manager()` or process
exit. Name validation rejected only empty, leading-dot, trailing-dot and
consecutive-dot names, so it bounded the *shape* of a name and not its size or
its number.

**Every logger owned an operating-system thread.** Construction built a
1,024-slot queue and unconditionally called `thread::spawn()`, so registry
cardinality *was* thread cardinality. Ten thousand loggers meant ten thousand
threads, each with its own stack.

**The names are frequently not the application's to choose.** Logger names are
derived from tenant, request, user, route and plug-in identifiers in ordinary
code, and the Rust `log` and `tracing` bridges derive them from a crate's
`target`. A library that logs per-target inherits a field whose cardinality its
caller controls. `log::debug!(target: request_id, ...)` compiles, reads
naturally, and leaks.

The three properties multiply rather than add. An unbounded key space is a
memory leak; the same key space driving a thread per entry is a thread
exhaustion for any caller whose input is attacker-influenced. And
`thread::spawn()` failing under that pressure panics, so the failure mode of
being attacked is a crash rather than degraded logging.

This was not theoretical for the convenience route:
`femtologging.info(…, name=…)` reached the same registry, so a call whose
`name` argument looked like a parameter accepted unbounded distinct values for
it.

## Decision

Bound every axis along which the registry and the dispatch machinery can grow,
and refuse rather than degrade, so that a process using the logging system with
attacker-influenced names consumes a bounded amount of memory and a bounded
number of threads.

### Bounded names

A logger name is validated before it reaches the registry, on every creation
path, against three rules in cheapest-first order:

| Rule                        | Bound                                                      | Rejection    |
| --------------------------- | ---------------------------------------------------------- | ------------ |
| UTF-8 byte length           | 255 bytes                                                  | `ValueError` |
| Dot-separated segment count | 32 segments                                                | `ValueError` |
| Control characters          | none (all of `char::is_control()`, plus `U+2028`/`U+2029`) | `ValueError` |

The byte check runs first so a hostile megabyte-long name is refused without
ever being scanned.

The control-character ban is not cosmetic. A logger name is rendered into every
formatted record, so a name containing a newline lets a caller forge a record
boundary in line-oriented output — the injection a log consumer is least able
to detect. The diagnostic for a rejected name quotes a bounded, control-escaped
prefix for the same reason: a rejection message must not reintroduce the
injection the rule exists to stop. The `log` bridge's refusal warning applies
the same quoting to the refused target, which is the more hostile of the two: a
target need not have passed validation to reach it.

The ban is stated in terms of line breaks a consumer recognizes, not in terms
of ASCII. Python's `str.splitlines()` breaks on `U+0085`, `U+2028` and `U+2029`
as well as on `\n`, so a rule that refused only the ASCII range would leave the
forgery available through a character the consumer still treats as a boundary.

The segment bound encodes an intent worth stating. Logger names describe
*component paths*, which are shallow. A 32-segment name is not a deeper
hierarchy; it is a request-derived string wearing a hierarchy's punctuation.

### Bounded registry

The registry holds at most 10,000 named loggers (`MAX_LOGGERS`) and **never
evicts**. Once the cap is reached, a request for a name that does not yet exist
is refused with `RuntimeError`.

Eviction was considered and rejected, and the reason is the whole design. A
logger is not a cache entry: it owns its handler set, its level, its
propagation flag and its drop counters, all of which are state a caller may
still hold a reference to and still be using. Displacing one would silently
redirect its records — records would go somewhere the caller did not configure,
with no error and no way to notice. A bound that corrupts behaviour when it
engages is worse than no bound.

Refusal also makes the failure legible. A `RuntimeError` naming the cap and
suggesting the fix tells a caller that its naming scheme, not the logging
system, is the problem, and it does so on the request that crossed the line
rather than later, when memory runs out.

`"root"` is exempt from the count and is created on demand. It is the fallback
both Rust bridges resolve to, so the registry must always be able to hold it
whatever a caller has already registered.

Direct and staged logger insertions check capacity under the registry write
lock before they mutate it. Runtime configuration also preflights the complete
impacted set before resolving logger objects, but those lookups acquire the
write lock separately. A concurrent writer can use the remaining capacity
between the preflight and a later lookup, so a refused configuration can leave
earlier logger objects registered even though its runtime changes were not
applied.

### Bounded dispatch

Loggers share a **process-wide, fixed-size pool of dispatch shards** instead of
each owning a worker thread. The pool holds at most four shards
(`DEFAULT_SHARD_COUNT`), clamped to the machine's available parallelism in
`[1, 4]`: a one-core machine need not spend four threads on logging, and a
64-core machine must not spend sixty-four.

Thread count is now a function of the machine rather than of the logger count,
which is the property the issue asked for. A logger is assigned a shard
round-robin at construction and keeps it, so each logger's records stay FIFO on
a single queue. The pool records the process that owns its workers. After a
`fork`, both inherited logger instances and newly constructed loggers detect
the changed process ID and bind to the child's pool before dispatching; the
parent's worker queues are never reused in the child.

Each shard bounds work twice:

- a **bounded job queue**, so a burst cannot grow memory without limit. Its
  depth is `1,024 × shard count`, so the pool scales with the machine while any
  one shard's depth stays proportionate to the pool it belongs to;
- a **pool of permits**, one per free in-flight slot, so a slow handler cannot
  turn a busy logger's backlog into an unbounded one. A bounded queue alone
  bounds memory but not latency: a logger that keeps logging while its handler
  is stuck would keep the queue full forever and never notice.

A permit travels *inside* the job it authorizes and is released from its own
`Drop`, after the handlers have run — or while a panicking handler unwinds.
Attributing the release to `Drop` rather than to a statement after the handler
loop is what makes the accounting hold on the panic path too.

Both refusals are returned to the caller, which counts the drop and warns about
it through the existing rate-limited warner. **The logging call itself never
waits**, which preserves the existing contract that a slow handler degrades
delivery rather than blocking application threads.

When the global `log` bridge filters one of its own warning targets, it mirrors
the warning to stderr instead of sending it back through the dispatcher.

### Bounded resource failure

Pool startup is fallible. A process at its thread limit cannot have a pool, and
that is a resource refusal rather than a logic error, so `Shard::start`
propagates the operating system's `io::Error` and the logger constructors
return it as `DispatcherError` (a `RuntimeError` on the Python side).

The failure is deliberately **not recorded**. A process that has closed loggers
may well be able to start the threads it could not start before, so a later
caller retries instead of being permanently poisoned by a transient refusal.

A panicking handler does not stop a shard. Each job runs under `catch_unwind`,
so one logger's misbehaving handler cannot silence the other loggers sharing
that shard, and cannot kill the worker that serves them.

### The Rust bridge fallback is part of the bound

`log` and `tracing` resolve a target to a logger, and neither crate offers a
way to refuse a record. The bridges therefore resolve through the same bounded
lookup as every other caller, and a target the registry refuses falls back to
`root` rather than panicking inside a logging macro. The `log` bridge emits a
rate-limited diagnostic for a refused target; the tracing layer currently falls
back silently. Falling back rather than dropping matches what a logging bridge
must do — a caller cannot be handed an error from `log::info!` — while still
keeping the target space bounded.

## Consequences

- A process whose logger names come from unbounded input consumes bounded
  memory and a bounded number of threads, and reports the bound being reached
  rather than dying when it is.
- A caller can no longer use one logger per request, tenant or user identifier
  without eventually seeing `RuntimeError`. This is a deliberate behaviour
  change and the reason the users' guide documents the field-based alternative.
- Loggers sharing a shard share a failure domain: a slow handler now delays
  other loggers on the same shard. Each logger's own in-flight budget is capped
  below the shard's depth, so one logger cannot consume every permit and crowd
  the others out of the queue. That bounds *admission*, not *delivery*: a
  handler that never returns blocks the shard's single worker while still
  holding its permits, so the other loggers on that shard can exhaust their own
  allowances and drop records even with permits left in the pool. The shard
  count — derived from the machine, and never one on a machine that reports
  more — is what keeps that from stopping the whole process, so it is a real
  trade-off and the reason the shard count is not fixed at one.
- Records dropped at the in-flight or queue bound are counted and warned about,
  so pressure is observable through `logger.get_dropped()`.
- The Loom models keep the pre-change topology. Under `--cfg loom` a logger
  owns its single shard and joins it on drop, because `loom::model` runs its
  closure repeatedly in one process: a process-global pool would carry one
  iteration's threads into the next, and an idle shard blocked on a primitive
  Loom cannot schedule deadlocks the model. Every existing model and
  `tests/heavy/loom-models.txt` therefore remain valid unchanged, and the
  production pool is exercised by the ordinary tests.
- The registry's bound is asserted by unit tests on the boundary arithmetic
  plus an end-to-end test that walks the registry to the cap, which only became
  writable once the shared pool existed — before it, that test would have
  started ten thousand threads, which is the defect itself.

## Alternatives considered

- **Evict the least-recently-used logger at the cap.** Rejected: a logger is
  not a cache entry. Its handlers and level are caller-held state, so eviction
  redirects records silently. See the registry section above.
- **Weak ownership of registry entries, reaped when the caller drops its
  handle.** Rejected: `get_logger` without a store is a legal and idiomatic
  call, and the returned object is immediately collectable, so weak entries
  would be reaped almost always. A logger's identity would stop being stable
  across calls, which breaks the singleton contract the API promises and that
  stdlib-compatible code depends on.
- **Explicit registration: make callers declare their logger names up front.**
  Rejected as the only route: it is the right discipline for configuration and
  is already available, but `get_logger` is a dynamic lookup by design and
  demanding registration would break every caller that names a logger at the
  point of use. The bound plus documentation achieves the same end without
  removing the dynamic route.
- **A hand-rolled semaphore or injected spawn budget rather than the operating
  system's own thread limit.** Rejected as speculative: it would invent a
  limiter for a limit the operating system already enforces, and nothing in the
  crate reads a capacity hint that could overflow. Propagating the spawn error
  discharges the "resource exhaustion without panicking" requirement directly.
- **Keep one worker per logger and bound only the registry.** Rejected: it
  bounds the wrong thing. The registry cap is 10,000, which at one thread each
  is still ten thousand threads — the amplification the issue exists to remove.
- **Shard the queue by logger hash, one shard per core.** Considered in the
  form of "let available parallelism set the count", and rejected for the
  unbounded case: `available_parallelism` reported 64 on a machine where
  logging needs four threads, so the pool is clamped. Machine size sets the
  ceiling, not the number.

## References

- Issue #432 and its folded findings `892a59c0`, `a25c11d3`, `b721c5d5` and
  `193b1941`.
- `rust_extension/src/manager/validation.rs` — the name rules.
- `rust_extension/src/manager/registry/mod.rs` — the registry cap.
- `rust_extension/src/logger/dispatcher/mod.rs` and
  `rust_extension/src/logger/dispatcher/shard/` — the shared pool.
- `docs/users-guide.md` — the caller-facing naming guidance.
- ADR 0004 (batching optimizations in consumer threads) — the equivalent
  single-consumer design for the file handler.
- ADR 0006 (environment seam taxonomy) — the seam discipline the dispatch
  worker's thread, channel and lock primitives follow.

## Addendum: module-root paths (2026-11-18)

The module-root move replaced single-file modules with directory modules, so
the reference list above now names `rust_extension/src/manager/registry/mod.rs`
and `rust_extension/src/logger/dispatcher/mod.rs`. Only the pointers changed;
the decision, its drivers and its consequences remain as accepted on
2026-10-16. This addendum records that edit rather than leaving an accepted
record silently rewritten.

## Addendum — 2026-11-28: zero-shard refusal and unexpected-job reporting

Two consequences of this decision were made explicit after the fact.

**A pool of zero shards is refused, not deferred.** `Shards::from_started`
returns `DispatcherError::invalid_pool` with an `io::ErrorKind::InvalidInput`
source when it is given no shard, so `Dispatcher::assign_shard` can answer with
a shard on every call rather than returning an option no caller could handle.
The refusal happens at construction, not at the first assignment: a pool that
cannot exist should not be constructible. This is the same invariant the "first
shard stored apart" shape encodes, stated as a reported error rather than an
unreachable panic.

**An unexpected job is a defect, not backpressure.** `AdmissionRefusal` has two
variants. `Record` is the ordinary capacity refusal: the record comes back, the
caller counts it and emits the rate-limited "dispatch capacity exhausted"
warning. `UnexpectedJob` describes a queue returning a job that `Shard::admit`
never sent, which no capacity condition can produce. It is reported through its
own stable diagnostic (`operation=producer_queue_dispatch`,
`refusal=unexpected_job`) rather than counted among capacity drops, because
reusing the capacity wording would hide a logic error inside expected load.
ADR-0007's decision on bounded cardinally is unchanged by either point.

## Addendum — 2026-11-29: safe publication of the pool and shard references

The shared pool and each logger's shard were published through `AtomicPtr`
values and read with `unsafe { &*pointer }`. Issue #698 rewrites both so the
crate can forbid `unsafe_code`:

- a published pool is a `Box::leak`ed `&'static Dispatcher`, stored in
  `static POOL: ArcSwapOption<&'static Dispatcher>`; a lookup copies the
  reference out of a lock-free load and publication stores a new `Arc`;
- a logger's shard is an `ArcSwap<&'static Shard>`; a post-fork rebind stores a
  new `Arc`, and `handles()` copies the reference out of a lock-free load.

The first draft used a read/write lock for each slot. A review finding showed
why that is unsound across `fork`: the child copies the lock word but not the
parent thread that holds it, so a lock held at fork time strands the child in
its first lookup or rebind, and no `fork` hook exists to clear it. `ArcSwap`
keeps the same leaked-reference shape with a lock-free writer and readers that
are wait-free: compare-and-swap, atomic reference counts, and a prepend-only
debt list, with no mutex or read/write lock in the default strategy. Upstream
documents two qualifications: a reader is lock-free rather than wait-free at
most once in roughly `usize::MAX / 4` accesses, and a thread holding more
guards than its fast slots (currently eight) takes a slightly slower path that
is still wait-free. Neither qualification blocks. A fork can therefore inherit
only atomic counters and stale debt slots, which at worst delay reclamation of
a retired `Arc`; no child operation waits on a vanished thread. A child's load
observes either the parent's pool (whose PID check rejects it) or the child's
replacement; neither blocks. The interrupted cases are audited in the
2026-11-30 addendum. The regression test
`test_a_child_progresses_while_the_parent_is_dispatching` waits for two logging
threads to enter their dispatch loops, forks ten times while they keep
dispatching, and requires every child to rebind, deliver its own record to its
own handler, and flush inside an alarm window. The companion
`test_a_child_progresses_while_a_parent_holds_a_shard_guard` uses a `test-util`
hook that parks a dispatch caller after the shard's `ArcSwap` load returns,
with the guard alive and the interpreter detached, then forks while it is
parked and requires the child to rebind and deliver. That exercises a fork
while a publication guard is held; it does not force a fork inside the load or
store operation itself. The addendum audits that case from the library's
implementation rather than claiming a test covers it. `POOL_STARTING_PROCESS`
remains a separate lock-free `AtomicU32` for the same reason: it is an
admission reservation held across worker starts, not a pointer, and a lock
there would strand a fork child.

The lifetime contract is unchanged: published pools are never reclaimed,
because a logger inherited from a parent can still dispatch through a shard
that belongs to the parent's pool. Replacing the slot in a child drops only the
`Arc` wrapper and leaks the parent's pool itself rather than freeing it.

Measured cost of the per-record lookup: an uncontended `ArcSwap` load plus the
reference copy is about 9.8 ns, against about 0.6 ns for the atomic load and
dereference it replaces. For scale, the same machine measures a crossbeam
`try_send` into an empty bounded queue at about 5.8–6.6 ns and an `Arc::clone`
at about 8.9–9.1 ns, both of which every dispatched record already pays; the
added lookup is therefore about one more `Arc::clone` on a path that already
performs a channel send and Arc traffic. That cost was accepted because the
alternative that is safe and fork-safe is a lock-free swap; the read/write lock
that was measured slightly faster (about 8.4 ns) cannot be made fork-safe.

## Addendum — 2026-11-30: property coverage and why Loom does not model publication

Two generated-sequence tests cover the publication transitions:

- `dispatcher_tests::a_pool_is_selected_exactly_by_the_process_it_records`
  takes a generated recorded owner and steps off a generated caller when the
  two collide, so both branches run on every case: the owner receives the
  published pool itself, and the non-owner receives nothing. Its companion
  `an_unpublished_pool_is_never_selected` asserts that an empty slot selects
  nothing for any caller.
- `worker_tests::every_reader_observes_the_last_published_shard` publishes a
  generated sequence of shards and asserts that each read observes the shard
  the last publication stored and the process ID it recorded. The companion
  `a_read_in_the_owning_process_never_rebinds` plants a foreign-owned rebind
  reservation and requires every read to leave it untouched, so a read that
  entered the rebind path is detected rather than a free word merely observed
  afterwards.

Loom does not model `POOL` or `DispatchState`'s shard field. `ArcSwap`
implements its fast path with standard-library atomics that `loom` does not
instrument unless the library itself is built against `loom`, and `arc-swap`
does not provide a Loom feature; both sites are also gated `not(loom)` because
a Loom model runs its closure repeatedly in one process and must not inherit a
process-wide pool from the previous iteration. The models cannot make these
load and store pairs deterministic, so the generated sequences assert the
observable transition contract instead. The publication sequence is sequential;
it is not a concurrency proof. The Python regression tests named above cover
the fork behaviour that Loom cannot reach.

A fork that lands *inside* a load or store is still not forced by any test.
What supports it is an audit of the two operations rather than an experiment.
`arc-swap` 1.9.5 publishes by swapping a whole pointer, and its only
mutex-based strategy is the `rwlock-strategy` feature, which this crate does
not enable and which is selected only by an explicit `RwLock<()>` strategy
parameter, never by the `ArcSwap`/`ArcSwapOption` aliases this crate uses. Each
thread owns a node in a prepend-only list; a fast slot in that node names the
pointer a load is protecting and the storage address it came from, and a reader
that finds no free slot falls through to a helping slot whose control word
carries a tagged generation.

Walking the interrupted cases against that structure. Two rules hold
throughout: a reader dereferences only a value it holds a reference to, and a
writer never waits for a particular thread. A reader's reference is one of
three: its own load, confirmed while the pointer was unchanged; its own load
after the confirmation observed a change and the writer had already paid that
load's debt, so the writer's pre-paid reference protects the original pointer;
or a protected replacement the writer handed it through the helping path. The
writer pays every debt it can see, and a colliding helping transaction is
resolved by the writer loading the storage itself.

- **An unconfirmed fast-slot debt.** The reader loaded the pointer, installed
  the debt in its node, and a writer swapped the pointer before the reader's
  confirmation load. If the reader survives, its confirmation settles the case.
  If the reader was another thread, the debt sits in a node whose thread did
  not survive the fork and is never dereferenced: the child's readers load from
  the storage, and the child's writer pays only slots whose encoded pointer
  equals the value it just swapped out, using its own valid reference. The
  slot's stale name is at worst paid harmlessly or left to leak.
- **An interrupted store.** A writer that swapped the pointer and vanished
  before releasing its extra reference leaves that reference uncounted down, so
  the retired `Arc` leaks. The storage already names the new pointer.
- **An inherited helping transaction.** Its control word carries a generation
  tag naming a storage address. A writer that meets it validates that address,
  loads the storage itself, and compare-and-swaps a protected replacement into
  the control; it never waits for the vanished reader. A surviving reader that
  finds a replacement uses the writer's already-protected value rather than
  relying on its own earlier load, so that path needs no valid debt of its own.
  If the reader never consumes the replacement, one handover envelope and its
  protected reference leak.
- **An inherited writer reservation.** The `active_writers` count on a node
  gates only that node's return to the unused pool. A reservation held by a
  vanished thread keeps its node out of reuse, leaking the node, and gates no
  reader, writer or other node.
- **A surviving thread's node.** The forking thread keeps its own node, and its
  earlier loads completed and paid their debts before it called `fork`, so the
  slots the child reuses are free or confirmed. Other threads' nodes are
  reachable only through the leaked list and are touched only by the paying and
  helping paths above, which never dereference their stale pointers.

None of these waits on a vanished thread, and none presents a dangling pointer
to a child operation. The observable consequence is a bounded leak of retired
allocations and dead nodes in a child that forked mid-operation, which matches
this decision's existing lifetime policy: published pools are never reclaimed.
`test_a_child_progresses_while_the_parent_is_dispatching` forks ten times while
two threads dispatch continuously. It does not measure how often a fork lands
inside a load or store, so the ADR does not claim it does; the audit above is
what covers that interleaving, and it is recorded as a source audit rather than
a verified interleaving.
