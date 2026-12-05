# RFC 0001: Host-owned logging shutdown

## Preamble

- **RFC number:** 0001
- **Status:** Proposed
- **Created:** 2026-12-01
- **Tracking issue:** [#734](https://github.com/leynos/femtologging/issues/734)

## Summary

Provide an explicit shutdown helper for application-owned logging resources.
The host chooses its scope and owns any `atexit` registration. Importing
femtologging, obtaining a logger, or importing a consuming library must not
register an exit callback. Do not introduce a trapping handler in this proposal.

This RFC makes no production change. Acceptance requires a maintainer decision;
a draft pull request does not accept the RFC. Phase 3 roadmap entries and
implementation issues must be added after acceptance, using the dependency
schedule below. Until then, the current application-owned shutdown procedure
continues to apply.

## Problem

A library can enqueue records successfully and still lose them when its host
exits without draining logging. The library cannot safely take ownership of its
host's handlers, exit ordering, or process lifetime. An automatic hook would
hide that authority decision rather than resolve it.

CPython registers `logging.shutdown()` with `atexit` and flushes and closes
handlers during normal termination.[^1] Synchronous emission, such as the
picologging model described in issue #734, removes an intermediate dispatch
queue; it does not prove that a handler has no buffers or that storage is
durable. The relevant distinction is who owns draining and closing resources,
not a claim that synchronous logging needs no cleanup.

## Current state

The [users' guide](../users-guide.md#shut-down-cleanly) requires producers to
stop, handler-owning loggers and propagation ancestors to flush, and handlers
to detach before close. Its example registers an application callback. The
[producer-consumer design](../rust-multithreaded-logging-framework-for-python-design.md#32-the-producer-consumer-data-flow)
explains the asynchronous boundary. The
[picologging migration guide, section 6](../picologging-migration-guide.md#6-shut-down-before-exit)
now supplies the migration evidence cited by issue #734: explicit flush,
detach, and close are required, and flush confirmation establishes neither
remote acknowledgement nor durability. This RFC preserves that distinction.

Relevant implementation seams are:

- `rust_extension/src/logger/flush.rs`: `FemtoLogger::flush_handlers` places a
  barrier behind queued work and shares a two-second deadline across its stages.
- `rust_extension/src/logger/flush_snapshot.rs`: handler snapshots retain
  owners and flush outside collection locks; failures do not skip later
  handlers while budget remains.
- `rust_extension/src/logger/dispatcher/shard/drain.rs`: shard barriers and
  drain waits provide dispatch ordering.
- `rust_extension/src/logger/python_api.rs`: Python flush entry points release
  the global interpreter lock (GIL) while waiting for workers.
- `rust_extension/src/manager/registry/mod.rs`: `flush_all_handlers` serves the
  Rust `log` bridge, with a separate deadline per registered logger. It neither
  establishes close authority nor provides an aggregate shutdown deadline.
- `rust_extension/src/shutdown.rs`: worker completion and terminal status
  helpers support individual handler lifecycles, not host-wide ownership.

Queued records retain handler snapshots. Removing an attachment alone cannot
retract records already accepted. `reset_manager()` is a test facility, not a
shutdown implementation. The users' guide also documents work outside network
handler close deadlines; a helper must not turn these into a stronger claim.

## Goals and non-goals

The helper should make authorized cleanup repeatable, ordered, and observable.
It must work for library records when the host adopts the library's resources
into its shutdown scope. A host that does not cooperate receives no automatic
exit guarantee.

Non-goals include import-time hooks, signal interception, exception trapping,
process termination, stopping application threads, replacing the shared
executor, changing record admission, and guaranteeing lossless delivery.
Implementation, dependency changes, and published API additions are out of
scope for this RFC change.

## Proposed design

### Authority and scope

Introduce a host-created `ShutdownScope` with an explicit inventory of logger
objects and handler objects. These names describe a proposed API, not an API
available in the current release. Construction registers nothing with `atexit`.
The host retains the scope and calls `scope.shutdown()` explicitly or registers
that bound method itself.

The inventory distinguishes owned handlers, which may be detached and closed,
from borrowed handlers, which may only be flushed with the owner's agreement.
Logger ownership here means authority over its attachments, not merely having
obtained its name. A library may supply an inventory to its host; it must not
infer that authority from a namespace prefix or from `get_logger()`.

Before shutdown, the host stops and joins every producer that can reach the
inventory, including producers outside a library namespace that share its
handlers. It also stops configuration changes. Inventory validation expands
propagation ancestors up to each propagation boundary, including `root` when
reachable, and records every attachment of each owned handler. Shared handlers
must have one closing scope. Conflicting owners, missing attachment authority,
or unsupported handler lifecycles fail validation before cleanup starts.

Existing logger barriers flush all attached handlers, not a selected subset.
Preflight must therefore enumerate every handler reached by each planned
barrier, including ancestor barriers, and reject the inventory if any borrowed
handler lacks its owner's flush agreement. Omitting that handler from the
inventory does not bypass this check. The initial helper does not introduce
selective flush support. Acceptance tests must include a logger with an owned
handler and an unapproved borrowed handler and prove rejection occurs before
any handler callback.

The first version uses a fixed inventory. Configuration changes after scope
creation require host revalidation before shutdown. A graph change detected at
shutdown fails preflight without detaching or closing anything; undetectable
external mutation violates the host's quiescence precondition. Strong
references keep inventoried resources alive until cleanup reaches a terminal
result.

### Ordering

After successful preflight, one caller performs these stages:

1. Snapshot the validated logger, propagation, attachment, and handler graph.
   Release collection locks before invoking callbacks or dropping resources.
2. Drain every contributing logger's accepted dispatch work, including loggers
   with no local handlers whose records propagate. Cover every relevant shard;
   a barrier on an ancestor alone is not a substitute for descendant drain.
3. Flush every handler-owning logger in the scope, including authorized
   ancestors. Complete all drain and flush attempts before closing any handler.
   Reuse existing barriers; repeated flushes of a shared handler are permitted.
4. Detach each owned handler from every inventoried attachment, then close each
   owned handler once by object identity. Never detach or close borrowed
   handlers. Preserve deterministic inventory order for independent closes.
5. Store a terminal report and release retained resources outside locks.

Failures are collected per resource and stage. One failure must not prevent
independent resources from being attempted. If dispatch drain is unconfirmed,
retain the affected attachments and skip their close: work may still hold
snapshots. A handler shared with an unconfirmed producer is also affected.
Report these resources as incomplete. A confirmed drain followed by a failed
handler flush permits detach and close, but the report preserves the flush
failure; close must not disguise it as success. A detach failure skips that
handler's close and is reported.

Handlers that forward to other handlers require an explicit dependency graph
and a verified ordering contract. Reject such graphs in the initial version
rather than guessing from attachment order. A later extension may support
acyclic forwarding graphs. Unrelated scopes and the Rust logging bridge remain
operational; this helper does not stop the shared dispatch pool.

### Idempotency and concurrency

Use an explicit `Open`, `Running`, and `Finished(report)` lifecycle. Invalid
preflight leaves the scope `Open`, so the host can correct its inventory. Once
cleanup starts, both success and partial failure become terminal. Repeated
explicit calls and the later exit callback return the stored report without
flushing closed handlers or closing resources again. Retrying incomplete
cleanup requires a new, explicitly validated scope after resolving the cause.

Concurrent calls observe the same operation and report. Re-entry from a handler
callback must return an `in_progress` result immediately rather than waiting on
itself. That result cannot claim completion. The implementation must detect
callback re-entry across worker threads as well as direct recursion. No scope
lock may be held while waiting for a worker or invoking user code. The eventual
terminal report replaces the transient result for subsequent callers.

### Results and bounds

The proposed `ShutdownReport` identifies each resource and records drain,
flush, detach, and close outcomes as confirmed, failed, or skipped, with a
reason. It contains no log payloads. Overall success requires confirmation of
all required operations; borrowed-resource close is outside those operations. A
close API that cannot confirm worker completion must be reported as
unconfirmed, even if it returns normally. Invalid inventories raise a typed
configuration error before any cleanup. Ordinary cleanup exceptions become
report entries; process-control exceptions are not silently swallowed.

This proposal does not advertise an aggregate wall-clock bound. Existing
per-operation deadlines apply where supported, while arbitrary Python
callbacks, close warnings, cleanup, and interpreter reattachment may delay
return. The helper must never add an unconditional worker join after a timeout.
A future bounded helper requires deadline-aware close contracts throughout; it
cannot be implemented by multiplying or wrapping today's flush timeout.

The explicit caller checks the report. An application-owned exit adapter may
emit a concise failure diagnostic to a host-selected independent sink, avoiding
recursive logging through handlers being closed. The adapter must contain its
own reporting errors and cannot make shutdown reliable if that sink blocks.
Returning a report from an `atexit` callback alone provides no user-visible
failure notification.

### Exit registration and interpreter lifecycle

The host owns `atexit.register` and, when needed before exit, `unregister`.
Explicit shutdown need not unregister: a later callback is a harmless repeat.
The helper must not modify exit registrations while callbacks run.

Callbacks run in reverse registration order.[^2] The host must arrange for
callbacks that still log to run before its shutdown callback, and for streams
and other handler dependencies to remain open until shutdown completes. The
same requirement applies to CPython logging shutdown when adapters share its
handlers. No ordering relative to independently registered third-party hooks is
promised. Explicit cleanup before interpreter finalization is preferred.

The exit path must use workers already running; it must not lazily start a
thread, fork, or recreate a missing dispatch pool. Python forbids starting
threads or forking from exit handlers from version 3.12.[^2] An unavailable
worker produces an incomplete report. Scopes belong to their creating process
and interpreter. An inherited scope after fork is invalid and must not wait on
inherited worker state; the child needs its own scope during normal execution.
Subinterpreter support requires separate validation and is not promised here.

## Contract limits

Successful shutdown confirms the reported local barriers and resource cleanup
under the quiescence and ownership preconditions. It does not promise:

- Persistence across power loss, `fsync`, or storage durability.
- Remote receipt, acknowledgement, processing, or exactly-once delivery.
- Recovery of records rejected by filters, full queues, transport errors, or
  exhausted retries. A successful network flush can include handled drops.
- Records emitted after producers were supposed to stop, or by later exit
  callbacks, destructors, or finalizers.
- Cleanup after `os._exit()`, an unhandled terminating signal, a fatal
  interpreter error, or process kill; `atexit` does not cover these paths.[^2]
- Progress when arbitrary user code blocks forever, or safe forced cancellation
  of Python callbacks.

## Alternatives considered

| Option                            | Authority and consequences                                    | Decision                         |
| --------------------------------- | ------------------------------------------------------------- | -------------------------------- |
| Host-owned explicit helper        | Makes ownership visible; requires host adoption               | Recommend                        |
| Import-time hook with opt-out     | Changes hosts that never consented; ordering remains implicit | Reject                           |
| Per-logger automatic registration | Duplicates shared closes and misses ancestor ownership        | Reject                           |
| Trapping handler                  | Cannot infer whole-process quiescence or close authority      | Defer                            |
| Neither                           | Keeps application boilerplate and the library integration gap | Fallback if contract is rejected |

Table 1: Shutdown policy alternatives.

Here, a trapping handler means a wrapper that intercepts emission or failure
and attempts cleanup or fallback output. Synchronous forwarding could reduce
one queue boundary but changes latency and still cannot establish durability or
host exit order. A bounded buffering trap also needs a host-owned drain. Signal
or exception hooks are broader process policy and remain excluded.

## Compatibility and migration

Existing applications keep their current shutdown code. After implementation,
hosts may replace that code with one validated scope and optionally register
its method with `atexit`. Libraries document their inventory and expose it to
hosts without taking over shared resources. No default changes, dependencies,
or changes to `basicConfig` or `dictConfig` are authorized by this RFC alone.
Public exports and stubs must arrive together with the eventual implementation.

## Acceptance and dependent delivery

A maintainer must accept the authority model, failure policy, and deliberately
limited timing contract. Record that decision and change the RFC status before
adding steps under phase 3, Configuration, compatibility, and ecosystem
integration. The following is a filing schedule, not active roadmap entries or
already-filed implementation issues. Allocate roadmap numbers against the
accepted branch to avoid collisions.

| Task to file after acceptance                        | Dependencies | Completion evidence                                                                                       |
| ---------------------------------------------------- | ------------ | --------------------------------------------------------------------------------------------------------- |
| A: Implement explicit scope inventory and validation | Accepted RFC | Ownership, shared attachments, propagation boundaries, mutation, and fork rejection tests                 |
| B: Implement ordered cleanup and reports             | A            | Drain-before-close, shared-close identity, partial failure, re-entry, and concurrent-call tests           |
| C: Validate host-owned exit integration              | B            | Fresh subprocess normal-exit and explicit-then-exit tests; no import registration or late worker creation |
| D: Publish host and library integration guidance     | B, C         | Executed examples, exports and stubs, limits, and migration review                                        |

Table 2: Proposed phase 3 tasks and dependency order.

Task B should extend the existing flush, GIL-release, and worker completion
fixtures, with deterministic barriers rather than sleeps. Generated graph and
operation-sequence tests should check that borrowed handlers never close and
owned handlers close at most once. Task C needs subprocess tests covering
callback ordering, borrowed stdlib handlers, incomplete drain, unavailable
workers, and non-recursive error reporting. Tests must distinguish local flush
confirmation from remote delivery. Negative tests must establish that an
uncooperative host receives no implicit shutdown.

The migration guidance integrated from `main` establishes a shared executable
example harness. Task D must reuse `tests/documentation_examples.py` and the
behavioural scenarios in `tests/features/documentation_examples.feature` for
published host and library examples, rather than duplicate their bodies in
fixtures. If a picologging Before/After pair changes, validate the source side
with `tests.picologging_baseline` as well as the target side with `make test`,
following the
[developer guidance](../developers-guide.md#source-side-migration-examples).
This integration changes the evidence and verification path, not the proposed
shutdown contract or the acceptance gate for phase 3 tasks.

Issue #734 remains incomplete until the RFC is accepted and merged and the
phase 3 tasks are filed with concrete issue links and dependencies. A draft RFC
pull request satisfies neither of those acceptance conditions by itself.

## Outstanding decisions

Reviewers must approve the recommended ownership policy and the choice to
retain attachments after an unconfirmed dispatch drain. Final public names and
report field spelling may be settled in task A without weakening this contract.
Support for forwarding handlers, subinterpreters, and an aggregate deadline
requires a separate proposal and evidence.

## Recommendation

Accept the explicit, host-owned helper contract and defer trapping handlers.
Keep exit registration with the application. This removes repeated shutdown
bookkeeping for cooperating hosts while stating precisely where records can
still be lost.

[^1]: [Python logging shutdown documentation](https://docs.python.org/3/library/logging.html#logging.shutdown).

[^2]: [Python exit-handler lifecycle documentation](https://docs.python.org/3/library/atexit.html).
