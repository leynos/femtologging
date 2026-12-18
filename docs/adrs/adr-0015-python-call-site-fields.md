# Architectural decision record (ADR) 0015: Python call-site fields

## Status

Proposed. This is the scope decision for [issue #728][issue]. Acceptance is
pending; no production behaviour changes here. After acceptance, an RFC must
specify the implementation. Phase 3 roadmap tasks may be added only after that
RFC is accepted. Merging this proposal alone does not complete issue #728.

## Date

2026-12-01.

## Context and problem statement

Python applications commonly inspect `LogRecord.pathname`, `filename`, `module`,
`funcName`, and `lineno`. CPython logging constructs these fields on the
producer before handler dispatch; its `args` can be a tuple or a single
non-empty mapping, rather than invariably a tuple.[^1] Picologging 0.9.3 also
constructs a record with source information and retains argument objects.[^2]
These capabilities do not establish equal frame-selection semantics or cost.

Femtologging needs a deliberate choice between source visibility and its cheap
producer path. Call-site capture must finish while the caller's frame exists;
worker-side inspection would identify the dispatcher. Retaining frames or raw
arguments instead would retain arbitrary application object graphs.

### Conformance basis and observed baseline

The implementation observations below refer to commit
`5856dc6b16153959d737c6ae616ad08624919575` (package version `0.2.0-beta1`). The
issue is the upstream scope authority. No separate terms of reference or
accepted call-site RFC is present. Recheck this baseline after a rebase.

- `FemtoLogger::py_log` in `logger/convenience_methods.rs` builds default
  source metadata after context validation and the logger level gate. It
  supplies a deferred exception/stack capture closure to
  `log_record_with_capture` in `logger/producer/mod.rs`.
- `convenience_functions.rs::log_at_level` already calls
  `capture_python_caller` before the level check in
  `log_with_explicit_metadata`. It attempts to read `co_filename`, `f_lineno`,
  and `f_globals['__name__']` through `sys._getframe(1)`. It neither bounds
  those strings nor captures a function name. Frame depth correctness is not
  established by the source comment and must be tested at the Python boundary.
- `log_record.rs::RecordMetadata` already owns `filename`, `module_path`, and
  `line_number`. Its `filename` can contain a path; its `module_path` is not
  necessarily CPython's filename-derived `module`.
- `formatter/python.rs::record_to_dict` exports metadata to the existing
  `handle_record` protocol. Python handlers are therefore not restricted to
  three string arguments, although message text is already final.
- `femtologging/_adapter_record.py::_make_log_record` passes metadata's
  `filename` as `pathname` and `line_number` as `lineno`; CPython derives
  `filename` and `module`. It supplies no `func` and sets `args=()`.
- `traceback_capture/limits.rs` bounds retained exception/stack strings with
  `CaptureLimits` and `CaptureBudget`. Its default aggregate allowance is 256
  KiB per capture, not a universal bound on an entire queued record.

Rust paths above are relative to `rust_extension/src/`. The
[picologging migration guide][migration] and the
[users' guide][stdlib-differences] describe the compatibility gap for Python
callers. Their blanket statements about missing source capture overlook the
partial module-level path described above.

[ADR 0012][interpolation] proposes caller-side message interpolation and owned
final text. It remains labelled Proposed in this tree; its presence is not
proof of approval or runtime implementation. This proposal agrees with its
ownership direction and does not authorize its implementation.

## Decision drivers

- Applications need accurate producer locations in native layouts and wrapped
  stdlib handlers, including calls through Python helper functions.
- Default logging must avoid frame inspection, including module-level calls
  and records rejected by the level gate.
- Native queues must gain no frame, code, traceback, message-argument, or
  globals references through this feature. Existing context propagation is a
  separate mechanism, not permission to retain more objects here.
- Capture must have explicit work and retained-byte ceilings. Truncation must
  remain observable rather than silently presenting a clipped path as exact.
- Performance thresholds must be release requirements, not unmeasured claims.

## Requirements

### Functional requirements

- **CS-1:** Offer the five source fields for Python calls as a per-logger
  opt-in, disabled by default. The originating logger decides once; parent
  propagation must neither recapture nor substitute the parent's policy.
- **CS-2:** Give direct logger calls, module convenience functions, and helper
  wrappers one defined caller-selection contract. Support a bounded explicit
  `stacklevel`; distinguish disabled, unavailable, and truncated capture.
- **CS-3:** Carry owned source data through `FemtoLogRecord`, native field
  resolution, `record_to_dict`, and `StdlibHandlerAdapter`. Extend the existing
  structured protocol rather than inventing another handler delivery mode.
- **CS-4:** Keep final-message delivery and empty stdlib `args`. Raw argument
  identity, deferred interpolation, and mutable message objects are excluded
  from this scope. Documentation must disclose that compatibility limit.

### Technical requirements

- **CS-5:** Reuse the producer admission and deferred-capture machinery. Level
  rejection and disabled capture perform no frame access. The RFC must define
  which filter prefix may execute before capture without hiding fields from a
  callback that can inspect them. Capture occurs before enqueue and without
  logger or manager collection locks held during Python access.
- **CS-6:** Bound frame traversal to at most 64 inspected frames per call and
  newly retained call-site strings to at most 2 KiB in total. These are
  proposed ceilings, not existing configuration defaults. Count every retained
  string copy, including derived basename/module text and truncation markers.
  No locals, globals mapping, source-file reads, or source-line lookup is
  needed.
- **CS-7:** Specify accounting alongside existing exception and stack budgets.
  The RFC must give a formula for combined retained capture bytes and a fixed
  allocation order; adding this feature must not silently multiply a purported
  shared budget. Retained-byte bounds do not bound interpreter allocations or
  arbitrary audit-hook execution time.
- **CS-8:** Meet the performance envelope below before release. A failed gate
  returns to this decision; it does not authorize silently raising thresholds.

## Options considered

| Option                            | Benefit                            | Cost or limitation                                    | Disposition |
| --------------------------------- | ---------------------------------- | ----------------------------------------------------- | ----------- |
| No source capture                 | Smallest producer cost             | Cannot support source-aware formatters                | Rejected    |
| Always capture                    | Closest ordinary stdlib experience | Charges every enabled caller                          | Rejected    |
| Global switch                     | Simple configuration               | Libraries change unrelated loggers' cost and exposure | Rejected    |
| Per-call switch only              | Fine-grained control               | Requires editing every call and complicates wrappers  | Rejected    |
| Per-logger opt-in                 | Local cost and privacy choice      | Explicit configuration needed                         | Selected    |
| Worker frame inspection           | Cheap producer                     | Reports the wrong thread and call site                | Rejected    |
| Queue live frames or raw args     | Preserves object identity          | Unbounded reachability, mutation, and finalizers      | Rejected    |
| Snapshot argument representations | Bounded owned text                 | Does not preserve raw `args` semantics                | Deferred    |
| New synchronous record mode       | Could retain raw arguments locally | Changes delivery and back-pressure contracts          | Deferred    |

_Table 1: Scope alternatives and their consequences._

## Proposed direction

Offer bounded source capture as a per-logger opt-in. Use owned data and the
existing structured handler path. Keep final messages and empty `args` at the
stdlib adapter boundary. This permits source-aware formatting without making
Python object retention part of the native record contract.

The RFC must reconcile the existing module-level capture with the new default:
turning implicit capture off is an intentional observable change. Document it
for pre-1.0 users and update all affected entry points together; do not retain
a parallel legacy capture path. Rust macros and bridges already supply source
metadata and must not trigger Python frame inspection.

Use PyO3's safe Python access initially, reusing the existing capture seam. Do
not assume extension functions contribute Python frames. Establish the correct
depth experimentally for each exposed entry point and exclude only known
internal wrappers. Any later C API optimization needs a documented ownership
contract and evidence against the same caller fixtures; private CPython frame
layouts are not an acceptable shortcut.

Treat `module` as the filename-derived stdlib field, separately from Rust's
`module_path` and Python's globals `__name__`. Preserve synthetic filenames
such as `<stdin>` without filesystem access. The RFC must specify empty and
unavailable values, Unicode truncation, out-of-range `stacklevel`, frame-access
failures, and process-control exception handling. It must also decide how
source fields interact with reserved context keys and existing serializers; no
network wire-format expansion is implied by this ADR.

### Performance envelope

The proposed release gate compares the candidate against the pinned pre-feature
revision on the same host, Python runtime, optimized build, and workload.
Report caller latency separately from fully drained throughput.

- Capture disabled: no frame lookups or new source-string allocations; median
  and p99 caller latency may regress by at most 5% for both rejected and
  accepted literal-message calls, measured separately.
- Capture enabled with a direct caller: added median caller latency must be
  at most 1 microsecond and added p99 at most 3 microseconds relative to the
  candidate with capture disabled. Drained throughput may fall by at most 10%
  for the declared file/stream workload with identical formatting and output.
- Exercise traversal at 1, 8, and 64 inspected frames, unavailable frames,
  exceptions plus stack capture, and saturated queues. The direct-caller
  latency ceiling does not claim to cover arbitrary wrappers or audit hooks;
  publish these bounded worst-case measurements separately.

Use at least ten paired, alternating measured runs after warm-up, record raw
samples and a 95% confidence interval for each delta, and require the upper
bound to meet the threshold. Inconclusive intervals require better evidence.
Use a controlled host for acceptance rather than treating shared-host noise as
a product failure. Compare against pinned picologging 0.9.3 and a recorded
CPython version with equivalent enabled source fields and sinks; those results
are context, not a substitute for the regression gate. No benchmarks have been
run for this documentation change, and no performance claim is made.

## Verification obligations

- **V-1 (CS-1, CS-2, CS-5):** Real Python boundary fixtures must identify the
  exact file, function, and line for instance, module, and wrapper calls. Count
  frame accesses to demonstrate zero work when disabled or rejected. Include a
  deliberately wrong depth as a negative control.
- **V-2 (CS-3):** A native layout and a wrapped stdlib formatter must render
  matching fields after drain. Exercise propagation with differing parent
  settings and a callback filter that inspects the captured location.
- **V-3 (CS-4, CS-6, CS-7):** Generated Unicode and synthetic filenames must
  obey the combined byte accounting and produce valid bounded strings. Use
  weak-reference lifetime probes around caller-local objects while workers are
  stalled, queues reject records, and shutdown drops pending records. Exclude
  existing context propagation from the probe so it cannot mask a new
  frame-retention defect. Seed an over-budget copy as a negative control.
- **V-4 (CS-8):** Publish raw paired benchmark evidence with build identity,
  runtime, host, sink, queue capacity, input distribution, and drain policy.
  Confirm the benchmark actually exercises source fields and distinguish
  dropped records from successful throughput.

These obligations are planned, not discharged. Pure Rust tests cannot prove
Python frame selection or reference release; those require the real extension
boundary on every supported interpreter lane. No formal proof is proposed for
interpreter behaviour. The finite mode matrix and ownership probes target the
specific failure mechanisms.

## Migration plan and roadmap requirement

1. Maintainer acceptance of this ADR, including the scope exclusion for raw
   arguments and the performance ceilings, was recorded on 2026-12-10.
2. [RFC 0005][rfc0005] covers the public configuration surface, exact frame
   selection, owned record schema, shared budget accounting, failure semantics,
   native layouts, adapter translation, and migration, reusing the baseline
   components named above.
3. Roadmap step [§3.7][roadmap] and its tasks 3.7.1 to 3.7.7 were added only
   after RFC 0005 was accepted. They sequence measurement and frame-boundary
   evidence before capture/schema implementation; make formatter/adapter
   integration depend on that schema; and make configuration, migration
   documentation, and release evidence depend on the integrated path. Each task
   links to the accepted RFC and its prerequisites. Coordinate with 3.5 message
   interpolation only where entry points or field resolution overlap; source
   capture must not require raw args support.
4. Approval of a separate implementation plan remains required. This ADR
   introduces no production changes and marks no implementation task complete.

RFC 0005 and its roadmap tasks were created only after their stated approval
conditions were met. Issue #728 remains open until its accepted ADR and RFC are
merged and the dependent roadmap tasks are filed.

## Baseline reconciliation at 6cb1ab63

The 2026-12-01 observations above refer to
`5856dc6b16153959d737c6ae616ad08624919575`, before the bounded Python message
interpolation change merged. At `6cb1ab6379fce46168e07ad638130c2a0da2aaeb`:

- `convenience_functions.rs::log_at_level` checks the logger gates before
  capturing and calls `capture_python_caller(py, 0)`. A `#[pyfunction]` adds no
  Python frame, so depth `0` selects the Python caller. The depth-1 read and
  `log_with_explicit_metadata` ordering in the earlier baseline are superseded.
- `log_at_level` dispatches through `py_log_with_boundary`, which still reaches
  `log_record_with_capture` with a deferred exception/stack capture closure.
- [ADR 0012][interpolation] was accepted in full on 2026-12-10, superseding
  the sentence above that calls it Proposed. Its message-interpolation half is
  implemented in roadmap task 3.5.1; its record-layout, configuration-wiring,
  and network-handler parts remain unimplemented under tasks 3.5.3 to 3.5.9.
- `RecordMetadata` and `record_to_dict` remain as observed. The existing filter
  view reads `module` from `module_path`; RFC 0005 moves that projection to the
  filename-derived call-site value when captured, while Rust-origin records
  retain their metadata fallback. Accepted decision 4 removes the `__name__`
  read, so Python-origin `module_path` is empty.
- `_make_log_record` receives `""` and `0` when location is absent, so the
  foreign-handler compatibility fallback to `<unknown>` and `0` (ADR 0020,
  [issue #733][issue733]) never applied. RFC 0005 maps an empty captured
  `filename` to `<unknown>` in the adapter, making that fallback real.
- For capture-disabled literal calls the 3% disabled-hot-path regression gate
  in [benchmark design §11.1][bench] is stricter than this record's 5% ceiling
  and governs that class; this record does not relax it.

## Known risks and limitations

Paths can disclose deployment layout or user names. Opt-in is the application
owner's choice; capture does not sanitize confidential filenames. Arbitrary
Python hooks can still run during frame access, so this is not a time sandbox.
The current convenience-function path changes when capture becomes opt-in.
Consumers of raw `args` still lack parity, even when all five source fields are
available. External serializers need explicit review before adding fields.

## Outstanding decisions

Maintainer acceptance of the proposed scope, bounds, and performance envelope
is pending. Exact implementation contracts belong to the subsequent RFC; they
must be resolved there before roadmap work is authorized. If measurement
invalidates the envelope, revise this ADR with evidence before proceeding.

## Addendum — 2026-12-10: acceptance

The maintainer accepted this record on 2026-12-10. This record decides
[issue #728][issue], and [RFC 0005][rfc0005] is the implementation RFC that the
acceptance authorizes. Phase 3 roadmap work follows acceptance of that RFC.

This addendum supersedes the Status sentence that acceptance is pending and the
Outstanding decisions sentence that maintainer acceptance is pending. The rest
of the record stands, except where the baseline reconciliation above corrects
the observed code and status details. [ADR 0012][interpolation], called
Proposed in the context above, was accepted in full on 2026-12-10.

## Addendum — 2026-12-17: RFC 0005 acceptance

[RFC 0005][rfc0005] was accepted on 2026-12-17, adopting all four
recommendations it left open. `stacklevel` is bounded to 1 to 64 with a
`ValueError` before the gate and walks beyond the stack yield `Unavailable`;
non-`Exception` `BaseException`s raised during frame access propagate before
admission while ordinary exceptions yield `Unavailable` with a lost-frame
record; the 2048-byte ceilings, 4 KiB scan window, and U+FFFD replacement are
accepted; and the `f_globals['__name__']` read is removed so Python-origin
`module_path` is empty and `module` is filename-derived from the call site.
This completes steps 2 and 3 of the migration plan above.

Roadmap step [§3.7][roadmap] tracks tasks 3.7.1 to 3.7.7, filed as issues #791
to #797. This record and RFC 0005 merge together; [#728][issue] records the
filed tasks and meets its acceptance criteria. Production work stays in those
separate issues, and step 4 remains approval of a separate implementation plan.

[issue]: https://github.com/leynos/femtologging/issues/728
[issue733]: https://github.com/leynos/femtologging/issues/733
[rfc0005]: ../rfcs/rfc-0005-python-call-site-fields.md
[roadmap]: ../roadmap.md#37-python-call-site-fields
[bench]: ../benchmarking-and-optimization-design.md#111-regression-gates
[interpolation]: adr-0012-message-interpolation-and-layout-styles.md
[migration]: ../picologging-migration-guide.md#10-rebuild-record-dependent-code
[stdlib-differences]: ../users-guide.md#differences-from-the-standard-library

[^1]: [CPython 3.12 logging reference](https://docs.python.org/3.12/library/logging.html#logrecord-attributes),
    including `Logger.findCaller`, `stacklevel`, and `LogRecord.args`.

[^2]: Picologging 0.9.3 source:
    [record construction](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logrecord.cxx)
    and
    [producer frame capture](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/logger.cxx).
    `Logger_logMessageAsRecord` uses `PyEval_GetFrame` and frame-back traversal;
    its caller supplies a fixed stack level of 1. This is not evidence that the
    public API honours CPython's `stacklevel` keyword.
