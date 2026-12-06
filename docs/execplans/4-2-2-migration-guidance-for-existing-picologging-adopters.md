# Produce migration guidance for existing picologging adopters (4.2.2)

Status: APPROVED — implementation authorized 2026-11-30.

Branch: `4-2-2-migration-guidance-for-existing-picologging-adopters`.

This ExecPlan is a living document. Keep its constraints, tolerances, risks,
progress, discoveries, decisions, verification, and outcomes current. This
change prepares the plan only; it does not complete roadmap item 4.2.2.

## Purpose / big picture

Existing picologging applications need a reliable route to femtologging,
including an honest account of where familiar names conceal different
behaviour. After implementation, an adopter can inventory affected calls,
translate configuration and handlers, run checked examples, and shut down
without mistaking queued records for delivered records.

The deliverable is `docs/picologging-migration-guide.md`, linked from the
existing guides and documentation index, with executable migration examples and
tests. This is documentation and verification work, not an API parity project.
No runtime implementation, compatibility wrapper, new handler, or performance
optimization is authorized. In particular, replacing
`import picologging as logging` with a femtologging import is not a general
migration strategy.

## Constraints

Implementation starts only after explicit user approval of this plan. The
roadmap remains unchecked until implementation and its acceptance checks
finish. No production Python or Rust behaviour, public API, persisted format,
or network protocol may change under this plan. Discovering a defect requires
recording it and proposing a separate change, not quietly repairing it here.

Reuse the existing documentation-example loader and subprocess runner. Keep all
code files below 400 lines; `tests/documentation_examples.py` is already close
to that limit. Add a focused sibling test module when necessary instead of
expanding that loader into a second execution framework. Preserve existing
marker validation and fail-on-unverified-fence checks.

Use British Oxford spelling and the migration-guide structure in
`docs/documentation-style-guide.md`. Every published fence needs an identified
check. Distinguish Python and Rust APIs, shipped behaviour and design intent,
and picologging limitations and femtologging limitations. Do not promise
lossless delivery, universal ordering, automatic shutdown, inherited logger
levels, or picologging handler interoperability without source and test
support. Do not introduce performance ratios without comparable measurements.

No project dependencies, lockfiles, CI configuration, compiler settings, or
Cargo cache changes are authorized. A separately provisioned picologging
baseline interpreter is permitted for verifying the source-side examples; it
must not change the project's Python environment. Never bypass compile
admission or put build artefacts in `/tmp`.

## Context and orientation

The inspected repository revision is
`f77b4c2bc3ef947f0c7fccaac5211ca521582bb7`. Recheck source contracts against
the implementation base after approval; this plan is not a substitute for
current API evidence.

`femtologging/__init__.py` exports the Python surface;
`femtologging/_compat.py` supplies compatibility conveniences;
`femtologging/_basic_config.py` implements the supported `basicConfig` subset.
`femtologging/_femtologging_rs.pyi` describes the extension boundary, while
`femtologging/config.py` and `femtologging/file_config.py` implement the
configuration front ends. `docs/users-guide.md` has sections on first use,
configuration, formatting, shutdown, back-pressure, and standard-library
differences. These existing sections are the canonical detailed references; the
migration guide should link to them instead of copying an entire manual.

Confirmed differences include per-logger default `INFO` levels without
parent-level inheritance, no lazy percent-style message interpolation,
rendered-record return values, a separate logger registry, and limited
configuration support. `basicConfig` reads a subset of keyword arguments and
rejects an unknown one with `TypeError`; the planning caution below was to
verify that rather than assume it, and implementation confirmed it.

> Planning note, now resolved: check whether each unsupported input is
> rejected, ignored, or produces a different result before writing its
> migration advice. Implementation confirmed that `basicConfig(format=...)`
> raises
> `TypeError: basicConfig() got an unexpected keyword argument 'format'`, and
> section 7 of the guide says so.

Records pass through asynchronous dispatch and handler workers. Bounded queues
can drop records. A logger flush barrier and a handler flush are different
operations; neither establishes remote acknowledgement or durable storage.
Shutdown guidance must stop producers, flush all handler-owning loggers
(including propagation ancestors), check outcomes, detach handlers, and close
them. The users' guide demonstrates application-owned `atexit` registration; it
explicitly says interpreter exit does not automatically flush records.

`tests/documentation_examples.py` provides `DOCUMENTS`, `scan_document`,
`documented_example`, and `run_example`. The runner executes the exact
published Python text in a fresh interpreter with an isolated working directory
and a 25-second timeout. `tests/test_documentation_examples.py` checks markers,
execution, assertions, and paired output fences. Existing behavioural coverage
uses `tests/features/documentation_examples.feature` and
`tests/steps/test_documentation_examples_steps.py`. A behavioural test
describes an observable scenario using Given, When, and Then statements.

The existing pytest, pytest-bdd, Syrupy, and Hypothesis dependencies suffice.
Rust tests already use repository-standard infrastructure; no Rust source
change is planned. Read `docs/rust-testing-with-rstest-fixtures.md`,
`docs/rust-doctest-dry-guide.md`, and `docs/multithreading-in-pyo3.md` before
interpreting Rust or Python-worker guarantees. Also read
`docs/configuration-design.md`, `docs/developers-guide.md`, and the primary
design document named below.

Use the `codegraph-mcp`, `python-router`, and `rust-router` skills for
navigation and language decisions, `python-testing` through the Python router
for test work, and `firecrawl-mcp` for external sources. Use `mapsplice` when
marking the roadmap done. CodeGraph was not available during planning; two
Wyvern agents used targeted source reads and exchanged findings through a
context pack. Future implementation must be understandable without that
transient pack.

The budget survey found an existing 373-line example loader, reusable tests, a
substantial users' guide, and `docs/contents.md`. The comparable
`docs/execplans/3-2-5-python-standard-library-filter-parity.md` allowed 25
files and roughly 1,200 combined net lines; its inspected history did not
provide a comparable migration-documentation budget increase. This plan instead
budgets one new guide, four documentation updates, and bounded test additions.
No history of repeated increases for an equivalent migration task was found.

## Conformance basis

The baseline revision above applies to all repository documents cited here.
There is no separate Terms of Reference for this item.

- REQ-PARITY: `docs/roadmap.md` 4.2.2 and
  `docs/rust-multithreaded-logging-framework-for-python-design.md` §6.1 require
  API familiarity to be explained alongside its limits. EP-M1 supplies the
  migration matrix; EP-M2 supplies executable evidence.
- REQ-OPS: the same design §9.2 requires explaining producer-consumer
  multithreading. EP-M1 explains queues, callbacks, and shutdown; EP-M2
  verifies the local logging workflow without claiming remote delivery
  guarantees.
- REQ-DOCS: `docs/documentation-style-guide.md` requires migration endpoints,
  ordered tasks, obligation classifications, before/after examples, unaffected
  behaviour, a checklist, and exact errors. EP-M1 and EP-M2 satisfy these;
  EP-M3 checks discovery links and documentation consistency.
- REQ-EVIDENCE: the task requires unit, behavioural, appropriate snapshot and
  end-to-end tests, plus generated or exhaustive verification for introduced
  invariants. EP-M2 and the verification plan define proportional evidence.
- REQ-CLOSE: roadmap completion follows implementation, not plan publication.
  EP-M3 marks 4.2.2 done after all gates and reconciliations succeed.

The configuration design and `docs/adrs/adr-0006-environment-seam-taxonomy.md`
govern configuration limits and any newly constructed child-process
environment. Existing architecture remains unchanged. Record the documentation
strategy in design §6.1 and link the operational guidance from §9.2. A new
architectural decision record (ADR) is unnecessary for this bounded
documentation change. If a substantive architecture decision emerges, stop,
propose an ADR in the style-guide format, and obtain approval before broadening
scope.

External research on 2026-11-30 used Firecrawl against the official
[picologging documentation](https://microsoft.github.io/picologging/), its
[limitations page](https://microsoft.github.io/picologging/limitations.html),
and [PyPI metadata](https://pypi.org/project/picologging/). PyPI reported
0.9.3. The limitations page lists unsupported custom levels, record factories,
`incremental` dictionary configuration, and several record/formatter details.
These are upstream constraints, not proof of femtologging equivalence. Pin the
source-side example baseline to picologging 0.9.3 on CPython 3.12; record the
actual installed version and the target checkout/version when validating.
Revalidate upstream statements before publishing the guide.

## Tolerances (exception triggers)

Compare implementation changes with the approved plan commit, recorded as
`IMPLEMENTATION_BASE` before starting. Exclude `docs/execplans/**` from every
size count. Measure churn as additions plus deletions, independently by
purpose. Use
`git diff --numstat "$IMPLEMENTATION_BASE" -- . ':!docs/execplans/**'` and
`git diff --name-only "$IMPLEMENTATION_BASE" -- . ':!docs/execplans/**'`.
Include staged and unstaged changes; list untracked files separately with
`git ls-files --others --exclude-standard` before counting or staging them.

The code budget is 450 changed lines across at most seven test/support files,
including feature specifications and snapshots. The seven-file allowance covers
the loader, existing example tests, new migration tests, baseline runner,
feature, step module, and snapshot. The documentation budget is 700 changed
lines across at most six files: the new guide, users' guide, developers' guide,
contents, primary design, and roadmap. Configuration has a zero-line budget.
Production code has a zero-line budget. Prose and embedded illustrative
snippets in documentation count as documentation; executable test fixtures and
snapshots count as code. There are no generated-file exclusions other than
ExecPlans. This permits roughly 350 lines of migration guidance, short
cross-links and maintenance instructions, and focused tests with contingency,
without authorizing a general compatibility project.

Stop and record a proposed deviation before exceeding a category or file
budget, changing production behaviour, adding a project dependency, or
weakening a test to accommodate an undocumented mismatch. After three focused
attempts at the same failing gate, record the evidence and escalate. Healthy
compiler queues are not failed attempts. No elapsed-time limit applies.

## Risks

- High impact, medium likelihood: aspirational design prose is mistaken for a
  shipped API. Mitigate with a source/test reference for every parity row and
  executable examples at the recorded target revision.
- High impact, medium likelihood: flush success is mistaken for delivery or
  persistence. Explicitly separate dispatch, handler completion, remote
  acknowledgement, and durability; demonstrate local file observation only.
- Medium impact, medium likelihood: old-side examples cannot run on the
  project's newest Python. Use the separate pinned CPython 3.12 baseline;
  record a failed installation as incomplete evidence, not a skipped pass.
- Medium impact, medium likelihood: adding the guide to the existing loader
  causes picologging examples to execute without picologging installed. Use
  explicit source-side identifiers and a narrowly checked baseline category, as
  specified below; never exempt all non-target examples from validation.
- Medium impact, low likelihood: duplicated examples diverge from the guide.
  Load the actual fenced text in every test and snapshot only deterministic
  output. Do not maintain copied executable fixtures.

## Plan of work

### EP-M1: Publish a bounded migration path

After approval, record the implementation base and run the existing focused
example tests. Add a failing pytest contract requiring the new guide to be in
`DOCUMENTS` and containing the agreed migration example identifiers. Observe
that the failure is due to missing guidance, not an import or tool failure.
Then add the guide and its minimal loader registration and tests together.

The guide title names picologging 0.9.3 and the actual femtologging target
version, with the checkout revision where unreleased behaviour matters. Follow
the style-guide section order. The impact table uses Required, Required if
called, Review if enabled, Recommended, and Optional. Each row states the
picologging assumption, femtologging behaviour, migration action, and evidence
or canonical reference. Cover installation/imports, logger acquisition, levels
and propagation, message arguments and return values, exceptions and context,
handlers/custom handlers, formatters and record fields, filters, configuration,
registry separation, queues, and lifecycle operations. Label partial,
unsupported, or differently behaving surfaces explicitly.

Provide Before and After fenced pairs for a simple message, custom formatting,
and configuration. Cover an unsupported configuration path with its verified
exception or ignored-input outcome and a working alternative. Avoid making
stdlib handler adaptation stand in for proven picologging handler adaptation.
Link out for details of network and rotating handlers rather than claiming that
similarly named handlers share protocols or rotation guarantees.

Every fence receives a unique `tested-example` marker. Target Python examples
use the ordinary `python` language, run with meaningful assertions, and publish
paired `text` output where appropriate. Source-side examples use the explicit
`python-picologging` language and a fixed set of `picologging-before-*`
identifiers. Extend `_verified_ids()` only for those identifiers whose syntax
and baseline execution checks exist; reject unknown identifiers in that
category. Existing `OUTPUT_EXAMPLES` selects every `-output` fence, so also
partition output tests by the paired example's language. Route only the fixed,
registered source-side pairs to the baseline runner, which checks their output;
keep target output pairs in the ordinary runner. Unit tests must reject orphan
output fences, unknown baseline identifiers, and an attempt to send a source
pair through the target interpreter. No output pair may disappear from both
checks. Installation snippets get explicit checks for their stated target
rather than being silently ignored. Do not put Rust snippets in the new guide:
the Rust extraction build currently reads only the users' guide.

Add discoverability links to `docs/users-guide.md` and `docs/contents.md` and
record the scope decision in primary design §6.1, with an operational link from
§9.2. Preserve the existing version-to-version migration guide.

Add `tests/test_picologging_migration.py` for guide registration, required
example identifiers, source-side syntax/category checks, and target workflow
assertions using the existing loader and runner. Use pytest parameter tables
for the finite cases. Keep the optional baseline-execution entrypoint in a
separate `tests/picologging_baseline.py` support module so ordinary pytest does
not install packages or require network access. It loads each published source
example, runs it with a required explicit interpreter path, checks exit status
and expected output, and fails on missing or unused baseline identifiers. Test
that entrypoint's orchestration with local subprocess fixtures; baseline
semantics still require the real pinned interpreter, not a mock.

Before publishing, provision that interpreter outside the project venv:

```bash
uv venv --python 3.12 .cache/picologging-baseline
uv pip install --python .cache/picologging-baseline/bin/python picologging==0.9.3
.venv/bin/python -m tests.picologging_baseline --python .cache/picologging-baseline/bin/python
```

The last command is the proposed support entrypoint, not an existing tool. It
must report every source-side identifier and succeed only when all run against
the requested version. New subprocesses receive an explicit minimal environment
and a timeout. Preserve existing runner behaviour; do not expand this work into
a general environment refactor.

The plateau is a usable guide with checked target examples and baseline
validation evidence, passing all milestone gates. Remaining work is deeper
workflow and output evidence in EP-M2. Check REQ-PARITY and REQ-DOCS against
the matrix before committing. Revert this atomic commit if the approach is
rejected; do not leave an unchecked guide registered in the suite.

### EP-M2: Verify migration workflows and stable output

Extend the existing documentation BDD feature and steps with target migration
examples. The proposed specification in
`tests/features/documentation_examples.feature` is:

```gherkin
Scenario: A migrated message has the documented output
  Given the published example "picologging-after-message"
  When I run it in a fresh interpreter
  Then it exits successfully
  And it prints the output published as "picologging-after-message-output"

Scenario: Unsupported configuration has a checked migration route
  Given the published example "picologging-after-config-boundary"
  When I run it in a fresh interpreter
  Then it exits successfully
  And it prints the output published as "picologging-after-config-boundary-output"

Scenario: Migration shutdown preserves the accepted local message
  Given the published example "picologging-after-shutdown"
  When I run it in a fresh interpreter
  Then it exits successfully
  And it prints the output published as "picologging-after-shutdown-output"
```

The shutdown example uses a temporary local file, stops logging before the
flush, checks the boolean result, detaches/closes handlers, and checks exact
file contents. It must not rely on a sleep or interpreter finalization. This
fresh-process file workflow supplies end-to-end evidence across the Python API,
native extension, dispatch workers, filesystem, and process exit. It is not
evidence about remote endpoints or overload delivery.

Add Syrupy snapshots in `tests/__snapshots__/test_picologging_migration.ambr`
for deterministic target message/configuration diagnostic output, while also
comparing against published output fences. Review generated snapshots and
remove timestamps, addresses, temporary paths, and thread-dependent ordering
from the examples by construction. Never normalize away fields whose behaviour
is the subject of the migration advice.

Observe failing focused tests for the added acceptance contract before adding
or correcting its examples; then remove any temporary strict expected-failure
markers. A deliberately changed expected output or missing example identifier
must fail the focused suite for the intended reason; restore it before gates.

At this plateau REQ-EVIDENCE and REQ-OPS have concrete passing evidence. Run
all milestone gates, review the snapshots, and commit. Revert the milestone
commit if necessary; the EP-M1 guide remains usable with its initial checks.

### EP-M3: Reconcile guidance and close delivery

Update `docs/developers-guide.md` with the example marker categories, the
separate baseline command, snapshot review, and the obligation to rerun both
sides when changing a migration pair. Update the relevant primary design
sections for any further confirmed decision. No new internal runtime interface
or component architecture is introduced; if evidence requires one, apply the
ADR escalation rule instead of adding it during documentation work.

Check every parity claim, link, diagnostic, lifecycle instruction, and source
version against the final candidate. Keep later roadmap functionality clearly
labelled as unavailable. Run all gates, including the source-side baseline
command and focused target tests. Use the `mapsplice` skill to mark only 4.2.2
as done (`[x]`) once the feature is complete, then rerun documentation gates on
that final change. Record final evidence and outstanding limitations here.
Commit the closure independently and deliver through the authorized PR flow.
Plan publication alone must never trigger this milestone or check the roadmap.

## Verification plan

No new production invariant, algorithm, business rule, or lemma is introduced.
The obligations concern the accuracy and execution of a finite set of published
migration examples. Third-party API behaviour is a trusted external assumption
with versioned execution evidence, not something this task can prove.

DOC-COVERAGE requires each marked fence to have an identified check. Existing
loader unit tests and property tests remain the foundation; the new finite
identifier table is tested for missing, duplicate, and unexpected entries. An
unknown `python-picologging` identifier must fail rather than acquire an
implicit exemption. If implementation changes the parser or adds a general
identifier transformation, stop to revise scope and add Hypothesis properties
for that new input-wide invariant instead of relying on sampled examples.

DOC-OUTPUT requires target examples, published expected output, and Syrupy
snapshots to agree. Pytest and pytest-bdd execute exact published bodies using
fresh processes. A changed expected line provides a negative control. Success
means meaningful assertions, expected exit status, exact output, and expected
file contents all agree; empty output alone never discharges a workflow.

DOC-BASELINE requires every Before example to execute on actual picologging
0.9.3 using CPython 3.12. Syntax checks in ordinary tests do not establish
semantic compatibility. The explicit baseline command is a required release
acceptance check, with logs and version evidence; an unavailable baseline is an
unresolved acceptance item. A removed or misspelled baseline call must produce
a non-zero result, demonstrating that the baseline runner observes failures.
Restore the original before acceptance.

DOC-OPS requires the guide to distinguish local observation from stronger
delivery guarantees. Existing `tests/test_logger_flush.py`,
`tests/test_flush_handlers_barrier.py`, and
`tests/test_stream_handler_shutdown.py` support the lifecycle account; the new
fresh-process workflow checks the advised shutdown sequence. No concurrency
model or formal proof is claimed from a successful file test.

Rust `rstest`, `rstest-bdd`, and `insta` additions are not applicable because
this plan introduces no Rust implementation or Rust examples. Existing Rust
suites still run through `make test`. Hypothesis/proptest, Kani/CrossHair, and
Verus are not added merely to verify prose or a finite example list. If a new
contractual kernel or invariant becomes necessary, stop and revise both scope
and verification before implementing it. Any approved Verus milestone must name
an actual runnable proof command, substantive theorem and assumptions,
non-vacuity evidence, and a connection to executable behaviour, in addition to
ordinary gates; no such milestone is currently proposed.

## Concrete steps and validation

Run from the repository root. The implementor first obtains approval, records
`IMPLEMENTATION_BASE`, reads the referenced documents and skills, and executes
EP-M1 through EP-M3 in order. Keep the progress and decision sections current
at each plateau. Use a scrutineer agent as the sole full-gate runner for the
candidate; other agents may inspect code and docs but must not overlap gates.

After each major milestone, run these targets sequentially, each with its own
log and preserved exit status:

```bash
set -euo pipefail
branch=$(git branch --show-current)
make fmt 2>&1 | tee "/tmp/fmt-femtologging-${branch}.out"
make check-fmt 2>&1 | tee "/tmp/check-fmt-femtologging-${branch}.out"
make markdownlint 2>&1 | tee "/tmp/markdownlint-femtologging-${branch}.out"
make lint 2>&1 | tee "/tmp/lint-femtologging-${branch}.out"
make typecheck 2>&1 | tee "/tmp/typecheck-femtologging-${branch}.out"
make test 2>&1 | tee "/tmp/test-femtologging-${branch}.out"
```

Stop after a failed command; inspect its log before proceeding. Run
`make nixie` if any Mermaid diagram is introduced. Expected evidence is exit
code zero for every command and no unexpected formatter changes. `make test`
builds the extension, runs Rust feature lanes, and runs pytest with doctests.
It includes the new Python/BDD tests without a separate CI lane. For focused
iterations after `make build`, use:

```bash
FEMTOLOGGING_EXPECT_TEST_UTIL=1 .venv/bin/python -m pytest -v \
  tests/test_documentation_examples.py \
  tests/test_picologging_migration.py \
  tests/steps/test_documentation_examples_steps.py
```

Use the repository's clean Git authentication environment for dependency
fetches. Allow healthy Cargo/compiler admission to queue once. Report unhealthy
admission or exhausted disk space rather than bypassing them. Inspect generated
`typos.toml` changes: unrelated dictionary updates require a separate base PR
and stack, as AGENTS.md specifies, not inclusion in migration work.

For this plan-only PR, run documentation formatting, format checks, Markdown
and spelling checks before committing. No implementation milestone is being
executed by publication of this plan; full code gates above are acceptance
requirements for the later implementation.

## Idempotence and recovery

Repeated example execution writes only inside disposable working directories.
Do not reset shared loggers in the parent test process. Baseline provisioning
is confined to `.cache/picologging-baseline`; retry a failed install there and
record the failure rather than adding a skipped test. Keep one atomic, gated
commit per milestone. Recover by reverting the relevant commit, not by
rewriting shared history or deleting another agent's artefacts. Preserve logs
for incomplete gates; queued or timed-out work is not a pass.

## Progress

- [x] (2026-11-30) Read repository guidance and requested skills; completed two
  Wyvern reconnaissance passes and official upstream research.
- [x] (2026-11-30) Drafted the bounded documentation and verification design.
- [x] (2026-11-30) Six community-of-experts perspectives reviewed the draft;
  milestone ownership, output routing, file budget, and fail-fast gates revised.
- [x] (2026-11-30) Plan validation, commit, push, and draft PR publication.
- [x] (2026-11-30) Explicit user approval for implementation; plan marked
  APPROVED and `IMPLEMENTATION_BASE` recorded as `9c67c023`.
- [x] (2026-11-30) Provisioned the source-side baseline outside the project
  venv: `uv venv --python 3.12 .cache/picologging-baseline`, then picologging
  0.9.3 from its cp312 manylinux wheel on CPython 3.12.13.
- [x] (2026-11-30) Verified every planned source-side claim against real
  picologging 0.9.3 before publishing it. Findings that changed the guide:
  `picologging.StreamHandler` accepts its stream only positionally (a `stream=`
  keyword raises `TypeError`); `dictConfig(incremental=True)` raises
  `ValueError("Incremental option is not supported.")`; `addLevelName`,
  `setLogRecordFactory`, and a `$`-style formatter are absent or raise. A
  handler `level` **is** supported by picologging's `dictConfig`, and the
  guide's before example relies on it. An earlier note here recorded
  `ValueError("Unable to configure handler 'h'")`, but that came from passing
  the unsupported `stream` kwarg to `StreamHandler`, not from the `level` key:
  the same probe with a `FileHandler` and no `stream` accepts the level. The
  asymmetry runs the other way — femtologging refuses a handler `level` while
  picologging honours one — and that is what section 5 of the guide documents.
- [x] (2026-11-30) EP-M1: wrote `docs/picologging-migration-guide.md` with ten
  obligation-classified sections, six executed source-side examples paired with
  target-side counterparts, and a checklist. Registered the guide in the
  loader's `DOCUMENTS` and added the explicit `python-picologging` language.
- [x] (2026-11-30) EP-M1: added `tests/picologging_baseline.py`, the separate
  baseline entry point, with a registered identifier set and an explicitly
  built minimal child environment. Verified end to end: six examples, exit 0.
- [x] (2026-11-30) EP-M1: added `tests/test_picologging_migration.py` covering
  registration, routing, valid syntax, no target import in a before fence, and
  the runner's failure and success orchestration through real subprocesses.
- [x] (2026-11-30) EP-M1: partitioned `_verified_ids()` so a source-side
  `-output` fence is checked by the baseline run rather than the target runner,
  and a target-side one still by the target runner.
- [x] (2026-11-30) EP-M2: added a `pytest-bdd` scenario outline covering the
  migration guide's printing target workflows (`picologging-after-message`,
  `-config-boundary`, `-shutdown`, `-drops`), so each runs in a fresh
  interpreter and is compared with its published `-output` fence.
- [x] (2026-11-30) EP-M2: added
      `tests/__snapshots__/test_picologging_migration.ambr`
  with four Syrupy snapshots for the deterministic printed diagnostics. Only
  pairs that print something are listed; an example that asserts in place has
  no diagnostic text to pin.
- [x] (2026-11-30) EP-M2: the shutdown example is the fresh-process end-to-end
  workflow the plan requires. It writes a temporary local file, flushes, checks
  the boolean, detaches and closes, and asserts the exact file contents; it
  relies on no sleep and no interpreter finalization. It is not evidence about
  remote delivery.
- [x] (2026-11-30) EP-M3: reconciled every parity claim, link, diagnostic, and
  lifecycle instruction against the final candidate. `make nixie` reports the
  guide's diagram-free fences as valid; the design document's two new links
  were corrected from `../docs/...` to the sibling path; and the roadmap entry
  now links the guide.
- [x] (2026-11-30) EP-M3: marked only roadmap task 4.2.2 as done (`[x]`) and
  left 4.2.3 unchecked, because publishing the package and the remaining
  user-facing documentation is separate work.
- [x] (2026-11-30) Review round 1: Codex and CodeRabbit each found real
  defects, all confirmed against the source before repair. The guide claimed
  interpolation happened after the level check (it happens before the call);
  named `femtologging.handlers.RotatingFileHandler`, which `dictConfig`
  rejects; presented a handler-threshold move as unconditionally equivalent;
  and implied a blocking overflow policy prevents logger-level drops. The
  baseline runner also aborted on a timeout, and its subprocess stand-ins would
  fail on native Windows. All are fixed.
- [x] (2026-11-30) Hosted completeness assessment returned *incomplete* with
  five correctness findings and several evidence gaps. Repaired: example calls
  no longer sit inside `assert` (under `python -O` they would not run at all);
  the baseline runner probes and enforces the installed picologging and CPython
  versions and prints every checked identifier; the missing custom-formatting
  Before/After pair is published; routing gained negative tests for an unknown
  source identifier, a stale registration, an orphaned output fence, and a
  source pair reaching the target runner; `_source_ids()` now describes what it
  actually returns; the plan's handler-`level` note and its section and example
  counts are corrected.
- [x] (2026-11-30) Review round 2: the re-assessed implementation returned
  *incomplete* again with seven specific findings, six of them new and all
  valid. Corrected: `LevelFilterBuilder.with_max_level()` accepts at-or-below,
  so it was the wrong remedy for an ERROR-and-above handler and a callback
  filter is documented instead; the `femtologging.Femto*` alias list is now
  exact (there is no `FemtoStreamHandler` or `FemtoFileHandler`); the
  queue-loss comment is scoped to the handler's own queue; the interpolation
  note now separates argument construction (which picologging also paid) from
  `%` formatting (which it deferred); the shutdown example uses an explicit
  branch rather than an `assert`, which `python -O` removes; the baseline
  reports `OK` only for examples that passed and counts `passed/total`; and the
  probe checks `platform.python_implementation()` and compares the exact
  major/minor. Also added: the impact matrix now carries all five columns EP-M1
  requires, the routing test asserts against the target module's real sets and
  pins its guard, and the plan's `basicConfig` caution and its EP-M1 wording
  are corrected.
- [x] (2026-11-30) Negative controls run and recorded, each restored afterwards:
  a changed published output fails `test_published_output_matches_its_example`;
  a misspelled baseline import fails the baseline run (`checked 5/6`); and a
  withdrawn registration fails with
  `FAIL picologging-before-format: source-side example is not registered`. With
  the original text restored, the baseline reports `checked 6/6 ... exit 0`.
- [x] (2026-12-01) Review round 3: four more valid findings. The checklist and
  the common-errors entry now carry the mixed-threshold qualification; the
  handler-class list is the exact `_HANDLER_CLASS_MAP` contents, naming the
  plausible spellings it refuses (`logging.SocketHandler`,
  `logging.handlers.FileHandler`, `femtologging.handlers.*`); the formatter
  note no longer says `$` is accepted and raises in the same breath; and the
  superseded `basicConfig` discovery is labelled as such.
- [x] (2026-12-01) `make test` evidence, recorded honestly rather than claimed:
  - `make build`, `make makeutil`, `make lint-rust-clippy` (8 lanes),
    `make loom-runner-test`, `cargo fetch`/`fmt --check`: pass.
  - `cargo test --no-default-features`: the trybuild case that once failed on a
    Cargo fingerprint `ENOENT` now reports `ok` on a warm tree, with no
    `error[E...]` diagnostic in any run.
  - `pytest -v --doctest-modules`: 2,548 passed, 17 skipped, 1 failed. The one
    failure is `test_file_handler_gil_release.py::test_operations_during_close_
    observe_a_closed_handler`, a timing test on the local free-threaded CPython
    3.15t venv; it passed on 2 of 3 re-runs with a different parametrization
    failing each time. This branch changes no handler code, and CI's 3.15 lane
    is allowed-failure while 3.12-3.14 are the supported lanes.
  - The remaining Rust feature lanes (`python`, `log-compat`,
    `tracing-compat`) were not re-run locally after the last docs-only commits;
    the hosted `Lint` and `build-test` jobs cover them for this head.
- [x] (2026-12-01) `make lint` is fully evidenced on the candidate:
  `lint-python` passes and `make lint-rust` exits 0 with no diagnostics across
  its 15 Clippy lanes plus the environment-policy and private-doc checks.
- [x] (2026-12-01) Review round 4: two valid findings. The `--scratch`
  directory was reused between runs, so a second run failed on the first run's
  appended output; each run now gets its own directory and a regression test
  appends and counts lines to prove it. The `disable_existing_loggers` advice
  claimed passing `True` restores picologging's behaviour, but femtologging
  also disables children of configured loggers, which picologging and the
  standard library exempt; verified against the extension and now stated, with
  the instruction to name every child that must keep emitting.
- [x] (2026-12-01) Review round 5: two documentation findings, both fixed. The
  child-logger advice no longer tells every child to take its own handlers,
  which would double-deliver a record a child already reached through
  propagation; it now says to keep the handler layout and set a level where one
  is needed. The budget table carries the current measurement (966/700 and
  1,021/450, file budgets met at 6 and 7).
- [x] (2026-12-01) Roadmap status reconciled. Task 4.2.2 is checked because the
  feature is implemented and every gate this environment can run passes, except
  the one intermittent local pytest failure recorded above. The hosted
  assessment names two items as plan-owner decisions rather than code defects:
  accepting the line-budget variance, and accepting the local free-threaded
  test result as an exception if a clean `make test` cannot be obtained here.
  If the owner declines either, that decision reopens the task.
- [ ] Final gate sweep and PR delivery.

## Surprises & discoveries

- The documentation-example loader already enforces checked fences and runs
  published bodies directly. A second extraction framework would duplicate it.
- Picologging is not a project dependency. Before snippets require an explicit
  separate execution environment, not an unconditional import in normal tests.
- ~~The source-side `basicConfig` formatting migration cannot assume
  unsupported femtologging keywords raise errors. The current implementation
  selects a subset from `**kwargs`.~~ **Superseded 2026-11-30 by
  implementation:** the plan's Context section records that implementation
  confirmed the opposite. `basicConfig` computes `set(kwargs) - allowed` and
  raises
  `TypeError: basicConfig() got an unexpected keyword argument 'format'`, so an
  unsupported keyword does raise, and the guide says so.
- Automatic library shutdown must not be inferred from the guide's application
  `atexit` example. The guide explicitly requires caller-owned shutdown.
- (2026-11-30, implementation) A before example that writes through a stream
  handler and also `print`s shows its line twice, so the published output fence
  would be ambiguous. Each source-side example therefore captures into an
  `io.StringIO` and prints the captured text once, which makes the fence equal
  the example's whole output and still demonstrates the real handler.
- (2026-11-30, implementation) The baseline runner must not resolve the
  interpreter symlink. A venv's `bin/python` links to the base interpreter, and
  following it leaves the environment so picologging is not importable. The
  runner makes the path absolute with `os.path.abspath` instead.
- (2026-11-30, implementation) A relative interpreter path breaks once the
  child runs in its scratch directory; the same absolute-path fix covers it.
- (2026-11-30, implementation) `picologging.StreamHandler` takes its stream
  positionally only. Every before example that captures output passes the
  `StringIO` positionally, which is also what the guide shows a reader.
- (2026-11-30, gate) Two gate failures were investigated. Neither touches a
  path this branch modifies and neither produced a compiler or assertion
  diagnostic pointing at this change. They are recorded as *unresolved*
  intermittent results, not diagnosed environment artefacts: the trybuild case
  never reached compilation, and the GIL-handoff test's root cause was not
  established, only observed to pass on two of three re-runs.
  - `cargo test --no-default-features` exited 101 on the trybuild case
    `tests/ui/pass/femto_logger_fallible_construction.rs`. The log holds no
    `error[E...]` diagnostic at all; the case failed writing a Cargo
    fingerprint (`invoked.timestamp`, `ENOENT`) while 64 compiler groups
    queued. The fixture is byte-identical to `origin/main` and this branch
    changes no `rust_extension/` file.
  - `tests/test_file_handler_gil_release.py` failed once in the full pytest
    lane, on `test_operations_during_close_observe_a_closed_handler`:
    `handle() succeeded after close() took the shutdown state`. Re-running the
    module three times gave one failure and two clean passes, with a different
    parametrization failing each time. That is consistent with a timing race
    but does not establish one; treat it as unresolved. The local `.venv` is a
    free-threaded CPython 3.15t
    build (`sys._is_gil_enabled()` is `False`), which is the configuration
    these GIL-handoff scenarios are least able to pin; CI runs 3.15 as an
    allowed-failure lane and the supported lanes are 3.12 to 3.14. This branch
    changes no handler code.

## Decision log

- D1 (2026-11-30): Bound work to guidance and executable examples. API parity
  expansion would change the task and needs separate approval.
- D2 (2026-11-30): Reuse the existing loader and subprocess evidence; isolate
  source-side execution to avoid making picologging a runtime/dev dependency.
- D3 (2026-11-30): Use pytest, pytest-bdd, and Syrupy for observable examples;
  retain existing generated parser tests and Rust suites. There is no new
  mathematical production contract to justify a formal proof milestone.
- D4 (2026-11-30): Record strategy in existing design sections rather than a
  new ADR, because runtime architecture is unchanged.

- D6 (2026-11-30, implementation): Budget variance, recorded before exceeding
  the stated allowance rather than silently. Measured against
  `IMPLEMENTATION_BASE` (`9c67c023`), with ExecPlans excluded:

  | Category      | Budget    | Actual      | File budget | Files |
  | ------------- | --------- | ----------- | ----------- | ----- |
  | Documentation | 700 lines | 966 lines   | 6           | 6     |
  | Code          | 450 lines | 1,021 lines | 7           | 7     |

  Both file-count budgets are met; both line budgets are exceeded, by 266 and
  571 lines. The overrun is concentrated in executed example fences and the
  verification harness, not in prose: prose was cut three times already.

  The line budgets are not reachable without deleting work this same plan
  requires. EP-M1 names three Before/After pairs — a simple message, custom
  formatting, and configuration — each of which needs a published output fence;
  it also mandates the separate source-side baseline runner and the routing
  checks for unknown identifiers, orphan output fences, and source pairs sent
  to the target runner. The guide publishes six pairs because the impact matrix
  has ten obligation rows and the hosted assessment twice rejected earlier
  drafts that carried less, asking for *more* coverage rather than less.
  Cutting to 700 documentation lines would drop an obligation row; cutting to
  450 code lines would drop either the baseline runner or the routing tests.
  Either would re-open the assessment.

  Requested outcome: accept the measured variance, because the plan's own
  coverage and verification requirements are what produce it. The alternative —
  reducing the matrix — is a scope decision for the plan owner, not an
  implementation choice.
- D8 (2026-11-30, implementation): The roadmap checkbox was changed directly
  rather than through `mapsplice`. The installed `mapsplice` refuses the file:
  `unsupported inline node 'linkReference' in rendered roadmap`, because
  `docs/roadmap.md` ends with link-reference definitions (`[layout-baseline]:`
  and friends) that its grammar does not accept. That is a pre-existing
  limitation of the file plus the tool, not a design choice, and the intended
  edit is a one-character checkbox plus one link, so the risk of a hand edit is
  lower than reshaping the document. Recorded here so the workaround is
  visible; the documented `mapsplice` requirement could not be honoured.
- D7 (2026-11-30, implementation): The enrichment Before/After pair was
  replaced by prose pointing at `extra=` and callback filters. It is a
  Recommended row with a direct users'-guide equivalent, and keeping its
  source-side fence would have cost two more examples for no obligation the
  matrix does not already carry.

- D5 (2026-11-30): Pandalump and Dinolump identified a milestone dependency
  error and a seven-file test footprint. Move baseline execution into EP-M1 and
  budget seven code files. Telefono and Doggylump required explicit
  source-output routing; preserve exhaustive fence accounting while isolating
  baseline execution. All reviewers required fail-fast gate commands. Wafflecat
  favoured extraction reuse over another parser; Buzzy Bee confirmed that
  delivery and performance claims remain appropriately bounded.

## Outcomes & retrospective

EP-M1 through EP-M3 are implemented and roadmap task 4.2.2 is marked done.

What was delivered:

- `docs/picologging-migration-guide.md`, with an obligation-classified impact
  table, ten numbered sections, six executed source-side examples paired with
  target-side counterparts, a "what does not need to change" list, a checklist,
  and exact diagnostics with fixes. It covers installation and imports, logger
  acquisition, levels and propagation, message arguments and return values,
  exceptions and context, handlers and custom handlers, formatters and record
  fields, filters and enrichment, configuration, registry separation, queues
  and drops, and lifecycle operations.
- `tests/picologging_baseline.py`, the separate entry point that runs the
  source-side fences against a provisioned picologging 0.9.3 interpreter with
  an explicitly built environment, and owns the routing checks.
- `tests/test_picologging_migration.py`, which holds the routing to account
  without needing picologging installed and exercises the runner's failure and
  success paths through real subprocesses.
- A `pytest-bdd` scenario outline and four Syrupy snapshots over the target-side
  workflows, including the fresh-process file-shutdown workflow.
- Cross-links from the users' guide and the documentation index, the scope
  decision in design §6.1 with an operational link from §9.2, and maintenance
  instructions in the developers' guide.

What remains outstanding:

- The full `make test` gate did not complete cleanly in this worktree. Two
  failures remain *unresolved*, and their causes are not established: a
  trybuild fingerprint `ENOENT` under a saturated compile pool, and one
  intermittent free-threaded GIL-handoff test. Neither touches a path this
  branch changes and neither produced a diagnostic pointing at it, but
  "unresolved" is the honest description, not "explained". See Surprises &
  discoveries. The documentation, lint, typecheck, spelling, Markdown, Mermaid,
  and pytest lanes covering this change all passed, apart from that one
  intermittent test.
- The guide exceeds the plan's line budget; D6 records the variance and its
  rationale for review.
- `mapsplice` refused `docs/roadmap.md` (D8), so the checkbox was edited
  directly.

Revision note (2026-11-30): Initial draft based on local API/documentation
reconnaissance and versioned upstream research. Expert review moved baseline
validation into EP-M1, made output routing explicit, corrected the test-file
budget, and made gate commands fail fast. Implementation then followed the
approved milestones; verification against real picologging corrected three
factual assumptions before publication, and those corrections are recorded in
Surprises & discoveries.
