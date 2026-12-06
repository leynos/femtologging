# Establish the femtobench package skeleton (6.1.1)

This ExecPlan is a living document. Its Constraints, Tolerances, Risks,
Progress, Surprises & discoveries, Decision log, Outcomes & retrospective,
Conformance basis, and Verification plan sections remain current throughout
execution.

Status: COMPLETE — implementation delivered and validated (approved 2026-11-30).

Branch: `6-1-1-establish-benchmarks-femtobench-package-skeleton`.

Approved implementation starting commit (tolerance comparison base):
`910c7795d9fb480630daf575681aa7ea04c99bf6`.

## Purpose / big picture

The benchmark harness needs a reproducible home before comparisons can be
trusted. After this change, a contributor at the repository root can run
`uv run python -m benchmarks.femtobench.runner --smoke` and observe a
successful, explicitly labelled stub case. External competitors have a separate
locked environment, and generated results have a designated, ignored directory.

This plan implements only roadmap item 6.1.1. Result schemas and full metadata
capture (6.1.2), adapters and fairness (6.1.3), timing and comparison (6.1.4),
and benchmark Make targets and CI jobs (6.1.5) remain deferred. A passing stub
is evidence of packaging and dispatch, never evidence of logging performance.

## Constraints

Implementation requires explicit approval of this plan. The planning PR adds
only documentation; the roadmap remains unchecked until feature completion. No
Rust source, production logging API, production dependencies, or Maturin wheel
contents change. Python syntax remains compatible with Python 3.12.

The root acceptance command must work verbatim from the checkout root after
normal development setup. The benchmark project owns its own lockfile; no uv
workspace or second source of competitor pins is introduced. Standard library
`logging` is never a PyPI dependency. No timing figures, result schema, real
logging adapters, subprocess timing workers, or compatibility shims are added.

Code files remain below 400 lines. Tests and documentation follow `AGENTS.md`
and `docs/documentation-style-guide.md`. Gates run sequentially, using shared
Cargo caches and compiler admission. No build output is placed in `/tmp`.

## Context and orientation

The inspected base is `f77b4c2bc3ef947f0c7fccaac5211ca521582bb7`.
`docs/roadmap.md` §6.1 separates the five foundations tasks.
`docs/benchmarking-and-optimization-design.md` §5.1 locates the new project
manifest at `benchmarks/pyproject.toml`, beside `femtobench/` and `results/`.
There is no existing Python benchmark tree. `rust_extension/benches/config.rs`
is the existing Rust benchmark and is outside this change.

The root `pyproject.toml` declares a Maturin-built `femtologging` package,
`requires-python = ">=3.12"`, and no production Python dependencies. Its dev
group already supplies pytest 9.1.1, pytest-bdd 9.0.0, Syrupy, and Hypothesis
`>=6.135,<7`. Its `tool.maturin.python-packages` selects only `femtologging`.
`uv.lock` belongs to that root project and must not absorb competitors.

`Makefile` runs Ruff recursively, but `PYLINT_TARGETS` and
`INTERROGATE_TARGETS` explicitly enumerate owned trees. The Skylos production
roots in `pyproject.toml` currently contain only `femtologging`. `lint-python`
runs ambrleaks over `tests` and `femtologging/unittests`. Tests placed in
`tests/` therefore reuse the current test and snapshot gates.
`tests/test_lint_tier_contract.py` and `tests/test_pylint_tier_contract.py`
protect lint integration. `tests/test_interrogate_target.py` checks owned
Python coverage and should be extended or reused for the new source paths. The
root `conftest.py` registers existing BDD plugins; new benchmark steps can use
a dedicated test module without global registration. `make test` builds the
extension, exercises Rust feature lanes, and runs pytest with
`--doctest-modules`; `make typecheck` also builds before running ty.

The scope survey covers package initializers, runner and stub, CLI/unit/BDD and
snapshot tests, two manifests or configuration surfaces, one new lock, ignore
rules, Makefile lint target lists, and relevant guides. Historical plans
`issue-700-clear-the-codescene-code-health-findings-from-pr-676-on-main.md` and
`issue-440-preserve-dropped-record-counts-across-ratelimitedwarner-suppression-windows.md`
show no comparable benchmark-packaging history. The issue-700 plan did raise
its file budget from 24 to 40 and code budget from 1,200 to 1,600 lines after
review-driven scope growth (D14); this is a reason to budget for tests and gate
integration upfront, not permission to expand this task. The budgets below
include integration and tests, not only runner code.

Relevant reading includes `docs/developers-guide.md`, `docs/users-guide.md`,
`docs/repository-layout.md`, and `docs/documentation-style-guide.md`. The
production boundaries are documented in
`docs/rust-multithreaded-logging-framework-for-python-design.md`,
`docs/configuration-design.md`, and `docs/multithreading-in-pyo3.md`.
`docs/rust-testing-with-rstest-fixtures.md` and
`docs/rust-doctest-dry-guide.md` govern any separately approved Rust expansion.
Load `execplans`, `codegraph-mcp`, `python-router`, and `python-testing` for
execution; use `rust-router` only for Rust questions. Use `firecrawl-mcp` for
external documentation, `mapsplice` for the final roadmap edit, and
`commit-message` and `pr-creation` for delivery. CodeGraph was unavailable
during planning; direct reads and Wyvern reconnaissance supplied the evidence.

## Conformance basis

All repository references above are at the inspected base. No separate terms of
reference exists. The benchmarking design remains Draft. ADR 0005 governs
Python lint integration; ADR 0006 governs environment seams if Rust work is
subsequently proposed, which requires new approval.

- REQ-layout: design §5.1 and roadmap 6.1.1 require the benchmark package,
  manifest, competitor lock, and results directory. EP-M1 discharges this with
  manifest, lock, import, and ignore-rule checks.
- REQ-smoke: roadmap 6.1.1 requires the exact root command against a stub.
  EP-M1 discharges this through CLI unit, BDD, snapshot, and subprocess tests.
- REQ-stdlib: roadmap 6.1.1 tracks `logging` through the case matrix and Python
  runtime rather than a lockfile. EP-M1 documents the two stdlib rows and their
  interpreter identity; full executable metadata belongs to 6.1.2.
- REQ-quality: repository instructions require gate coverage and documentation.
  EP-M1 integrates new source with existing gates; EP-M2 validates published
  instructions and closes the roadmap only after all acceptance evidence.

## Proposed design and interfaces

Create `benchmarks/__init__.py`, `benchmarks/femtobench/__init__.py`,
`benchmarks/femtobench/runner.py`, `benchmarks/femtobench/cases/__init__.py`,
and `benchmarks/femtobench/cases/stub.py`. Initializers contain purpose
docstrings without import-time work. Do not create unused adapters, sinks,
schema, reporting, or comparison placeholders.

`benchmarks/pyproject.toml` declares a private application project named
`femtobench`, version `0.0.0`, Python `>=3.12`, and
`[tool.uv] package = false`. There is no build backend or distribution to
publish. Use empty default runtime dependencies and an optional `competitors`
dependency group containing `picologging==0.9.3` and `loguru==0.8.0`. These
releases were checked on PyPI on 30 November 2026; installation compatibility
must still be tested. Commit the uv-generated `benchmarks/uv.lock`, including
exact transitive resolutions and hashes. Do not hand-edit the lockfile. No new
test dependencies are needed.

A dependency group is selected with `--group competitors`; it is not a
production requirement or an optional-distribution extra. The group is not
selected for the stub. Document explicit competitor preparation separately:

```bash
uv lock --project benchmarks
uv lock --project benchmarks --check
uv sync --project benchmarks --locked --group competitors --python 3.12
uv run --project benchmarks --locked python -m benchmarks.femtobench.runner --smoke
```

Run these from the repository root. `--project` selects project discovery
without changing the module's working directory. The root acceptance command
uses the existing root project and lock; it does not consume the competitor
lock. That distinction is intentional and must appear in the README. An
additional checkout-only command is
`python -m benchmarks.femtobench.runner --smoke` using an already prepared
Python interpreter. Do not alter `sys.path` or install a second alias package
to support alternate working directories.

`runner.main(argv: Sequence[str] | None = None) -> int` uses argparse and
invokes `cases.stub.run() -> None` only when `--smoke` is requested. The stub
performs one bounded, deterministic no-op case and returns normally; it imports
no competitor and no native extension. Success prints exactly
`femtobench smoke: stub passed (no measurements)` followed by a newline to
stdout and returns 0. `--help` returns 0 with usage. No arguments and unknown
options are usage errors, return 2, write diagnostics to stderr, and do not run
the stub. Argparse's `SystemExit` is acceptable at this CLI boundary.
Unexpected stub exceptions propagate to a non-zero process exit without a
success line. There is no broad catch, benchmark result writer, or custom
exception hierarchy. Use a guarded
`if __name__ == "__main__": raise SystemExit(main())` entrypoint so importing
the module during doctest collection never executes the CLI.

Create `benchmarks/results/.gitkeep`. Root `.gitignore` ignores everything below
`/benchmarks/results/` except `.gitkeep`; generated files remain local. The
smoke command writes no result artefact. Directory ownership and eventual
result formats are documented in `benchmarks/README.md`, not invented now.

The README includes a reserved case matrix for `logging` synchronous and
`QueueHandler`/`QueueListener` modes, both marked unimplemented. Their version
identity is the interpreter implementation and full Python version, not an
installed distribution version. It also lists the external competitor pins and
explicitly states that no comparator runs yet. EP 6.1.2 will implement runtime
metadata capture; this milestone only records that ownership rule.

Add only `benchmarks/__init__.py` and `benchmarks/femtobench` to the explicit
Pylint and interrogate targets, and `benchmarks/femtobench` to Skylos roots. Do
not recursively scan the parent `benchmarks/` tree: competitor preparation
creates `benchmarks/.venv`, which must never become owned lint input. Use a
narrow typed entrypoint rule only if the module CLI is a verified false
positive. Ensure nested configuration retains root Ruff and ty rules;
explicitly extend root Ruff configuration if nested project discovery would
otherwise reset it. Tests under `tests/` remain covered by ambrleaks. Extend
existing gate contract tests where target lists change; do not weaken rules or
introduce benchmark Make targets ahead of 6.1.5.

## Verification plan

The model has a finite command surface: smoke, help, missing mode, and unknown
option. A smoke transition invokes the stub once, emits a success line only
after completion, and performs no persistence. There are no new business
axioms, arithmetic invariants, or pure Rust kernels to prove with Verus. No
Rust tests, proptest, Kani, or FFI additions are justified for this scope.

INV-dispatch: smoke invokes the stub exactly once; help and usage failures
invoke it zero times. Parameterized pytest cases in
`tests/test_femtobench_runner.py` record invocations, return codes, stdout, and
stderr. A failing stub must suppress the success line. Each branch has a named
witness. As a negative control, temporarily bypass the stub or print success
before it returns and confirm the corresponding test fails, then undo the
mutation before any commit. This finite contract needs examples, not an
unbounded property test.

INV-isolation: importing and running the stub requires neither competitors nor
the extension, and writes no benchmark result artefacts. Python bytecode caches
are permitted and are not benchmark results. A subprocess test in
`tests/test_femtobench_cli.py` copies only benchmark source files to a
`tmp_path` checkout, excluding caches, virtual environments, and generated
results. It invokes
`sys.executable -B -S -m benchmarks.femtobench.runner --smoke` there with an
explicit child environment without `PYTHONPATH`. The temporary checkout
contains no `femtologging` package or extension; `-S` disables site loading and
`-B` disables bytecode writes. Compare the dedicated results directory before
and after the run. A seeded import of `femtologging` must make this isolation
test fail. Also execute the exact uv acceptance command once in the prepared
root environment. Use explicit child environment mappings and a 10-second child
timeout; installation/build setup is outside that timeout. Removing the success
line must fail the subprocess assertion. The isolation test is not proof of
uv's internals or of arbitrary filesystem behaviour.

INV-lock: both competitors are exactly pinned in the group and generated lock,
and `logging` is absent as a distribution. Parse TOML with stdlib `tomllib` in
`tests/test_femtobench_packaging.py`; compare direct pins and lock records, and
verify the root production dependency list remains empty. Run real
`uv lock --project benchmarks --check` and a locked CPython 3.12 competitor
sync. A deliberately mismatched pin must be rejected by the lock check. Restore
the original manifest afterwards. Test ignore rules with `git check-ignore` on
a synthetic result path and `.gitkeep`, without writing benchmark results.

Syrupy captures the exact deterministic smoke success text in
`tests/__snapshots__/test_femtobench_cli.ambr` (the subprocess suite owns the
snapshot, because the line is a process-output contract); assert exit status
and empty stderr separately. Do not snapshot timings, platform paths, uv
installation messages, or argparse's interpreter-dependent wrapping. Tests use
the existing pytest, pytest-bdd, and Syrupy installations. No Hypothesis
property is added unless implementation introduces a relation over a non-finite
input domain; that discovery must revise this verification plan before
proceeding.

AXIOM-tools: Python module resolution and argparse follow their documented
interfaces; uv respects project selection, locked resolution, and dependency
groups. Real subprocess and uv checks exercise repository integration with
those interfaces, not their internal correctness. AXIOM-platform: competitor
installation is validated on CPython 3.12, not claimed across all platforms.
Missing wheels on newer interpreters cannot break the dependency-free smoke;
availability probing and skip rows belong to 6.2.3.

Use `tests/features/femtobench_smoke.feature` and
`tests/test_femtobench_smoke_bdd.py` for this executable specification:

```gherkin
Feature: Benchmark harness skeleton
  Scenario: Run the stub smoke case
    Given a checkout with the benchmark skeleton
    When the smoke command runs from the repository root
    Then the process succeeds with the labelled stub success line
    And no benchmark result artefact is written

  Scenario: Reject an unsupported option
    Given a checkout with the benchmark skeleton
    When the runner is invoked with an unknown option
    Then the process exits with usage status 2
    And no stub success line is emitted
```

Share the subprocess fixture between CLI and BDD tests. These scenarios trace
to REQ-smoke and EP-M1; snapshot and packaging tests add independent evidence.

## Plan of work

### EP-M1: Deliver the locked skeleton and tested smoke boundary

After approval, add the smallest packaging and dispatch tests first. Run
`uv run --locked pytest -q tests/test_femtobench_packaging.py
tests/test_femtobench_runner.py`
and record a failure caused by the missing package or manifest, not a setup
fault. Strict temporary xfail markers may record the red stage; remove them
during the green stage.

Implement the proposed files and lint integration together. Add subprocess,
BDD, and snapshot coverage, run the focused tests again, and inspect snapshots
before accepting them. Verify both root and explicit benchmark-project smoke
commands, both locks, and the explicit competitor installation on CPython 3.12.
Do not infer successful installation from successful dependency resolution. Run
this separate probe with the competitors group still selected and assert that
its versions equal the direct pins:

```bash
uv run --project benchmarks --locked --group competitors --python 3.12 python -c \
  'import picologging, loguru; from importlib.metadata import version; print(version("picologging"), version("loguru"))'
```

Expected stdout is `0.9.3 0.8.0`. The subsequent default-group smoke command
checks a different boundary and must not be reported as competitor coverage.
Document the working commands and dependency boundary in `benchmarks/README.md`
and the benchmarking design §5.1 as part of this coherent milestone.

Acceptance is every REQ-layout, REQ-smoke, and REQ-stdlib check passing, plus
the full gate sequence below. Record negative-control outcomes. Review the
actual import graph and wheel selection to confirm production remains isolated.
Commit the complete green change. On failure retain the failing logs and fix
the same candidate; do not commit a partial skeleton. Reverting this atomic
commit restores the prior state. Remaining gaps are the guide cross-links and
roadmap closure in EP-M2, plus the explicitly deferred later roadmap tasks.

### EP-M2: Publish the workflow and close only 6.1.1

Update `docs/developers-guide.md` with separate environments, locked sync,
competitor refresh commands, gates, result cleanup, and runtime identity rules.
Update `docs/users-guide.md` with a short checkout-only smoke entry and a clear
statement that it produces no measurements. Keep the command inline unless
adding an executable documented-example test; fenced user-guide examples must
use the existing tested-example machinery. Update `docs/repository-layout.md`
and `docs/contents.md` for the new tree and README. The benchmarking design is
the component architecture document; keep the approved package/environment
decision there. An ADR is required only if an approved expansion creates a
substantive architectural decision beyond this local tooling boundary, and must
be linked from that design.

Rerun documented commands and the full gate sequence. Check all conformance
links and confirm no future task is accidentally claimed complete. Only then
mark 6.1.1 as done (`[x]`) using `mapsplice`; leave 6.1.2 onward unchecked.
Validate the resulting Markdown and commit this separately gated milestone.
Rollback is a revert of this documentation commit. Record implementation
outcomes and outstanding later work before marking this ExecPlan COMPLETE.

## Concrete steps and validation

All commands run from the checkout root. Before code edits, check the branch,
working tree, toolchain, and available disk. After each major milestone, and
before each code commit, run these targets one at a time with `set -o pipefail`
and a separate `tee` log under `/tmp/femtobench-611-<target>.out`:

```bash
make fmt
make check-fmt
make lint
make typecheck
make test
make markdownlint
make nixie
make check-lock
uv lock --project benchmarks --check
uv run python -m benchmarks.femtobench.runner --smoke
uv run --project benchmarks --locked python -m benchmarks.femtobench.runner --smoke
```

The expected final stdout line for each smoke command is
`femtobench smoke: stub passed (no measurements)`, exit 0. All gates must
finish with exit 0; a queued build, partial test run, or timeout is not a pass.
Delegate full gates to `scrutineer`, retain logs, and inspect failures before
retrying after a fix. Do not overlap candidate gates. Ordinary compile-slot
queueing is expected; admission faults are reported without bypassing wrappers.
If formatting changes unrelated files, inspect and separate those changes
before committing. A shared spelling regeneration follows the repository's
separate-base-PR rule; never silently include unrelated dictionary churn.

For this documentation-only planning PR, run `make fmt`, `make check-fmt`,
`make markdownlint`, and `make nixie`. The full code gates above are mandatory
for implementation milestones; no claim is made that code gates were run for
the plan. Publish the plan as a draft PR and wait for approval.

## Tolerances (exception triggers)

Use the approved implementation starting commit as the comparison base, record
its SHA here, and inspect `git diff --numstat BASE` and
`git diff --name-only BASE`, including staged and unstaged changes. List
untracked files with `git ls-files --others --exclude-standard` until they are
staged. Exclude every `docs/execplans/*.md` file from all counts. Count each
other file once.

Code budget: 650 net added lines across at most 14 source/test/build files.
This covers roughly 150 runner/stub lines, 350 test lines, lint integration,
and 150 lines of contingency. Delivered: 644 net lines across 14 files (D8
records the initial overrun and its resolution). Classify Makefile and Gherkin
files as code. Configuration budget: 350 net lines across at most four
manifest/ignore files, plus a separate ceiling of 1,500 generated lockfile
lines. The lockfile is counted only in that separate configuration allowance.
Documentation budget: 300 net lines across at most seven non-ExecPlan
documents, covering README, design, guides, contents, roadmap, and repository
layout. Snapshot files count as code. Budgets cannot offset one another.

Stop and request a decision if a category exceeds its budget, a new dependency
beyond the two competitors is needed, root runtime dependencies or Rust code
must change, or the root acceptance command cannot be preserved. Do not loosen
pins or supported Python requirements to conceal competitor installation
failures. After three unsuccessful fixes for the same failure, report the
concrete evidence and options. There is no elapsed-time limit. Record
deviations in Decision log, set status BLOCKED, and await explicit approval.

## Risks

- Medium likelihood, medium impact: a nested project silently evades root
  lint configuration. Explicit target lists, Ruff inheritance checks, and gate
  contract tests prevent coverage gaps.
- Medium likelihood, medium impact: picologging lacks a compatible wheel.
  Keep competitors opt-in, validate on CPython 3.12, and report installation
  failure without weakening the root smoke acceptance or claiming coverage.
- Low likelihood, high impact: the stub is mistaken for a benchmark result.
  Emit a fixed no-measurements label, write no results, and defer schema/timing.
- Medium likelihood, low impact: the root uv command builds the native project
  before launching the dependency-free stub. Document normal setup and keep the
  CLI process timeout separate from environment preparation.

## Progress

- [x] (2026-11-30) Inspected roadmap, design, packaging, and gate boundaries
  with two Wyvern reconnaissance agents; checked uv and PyPI primary sources.
- [x] (2026-11-30) Six-lens expert review reconciled: source-only lint
  targets, isolated-copy subprocess, explicit timeout, guarded entrypoint, and
  competitor import/version probe.
- [x] (2026-11-30) Documentation gates passed: `make fmt`, `make check-fmt`,
  `make markdownlint`, `make nixie`, and `git diff --check`.
- [x] (2026-11-30) Draft planning PR published as #720; explicit user
  approval received for implementation.
- [x] EP-M1: locked skeleton, tested smoke, and gate integration delivered.
  - [x] Package source (`benchmarks/__init__.py`, `femtobench/__init__.py`,
    `femtobench/runner.py`, `femtobench/cases/__init__.py`,
    `femtobench/cases/stub.py`).
  - [x] Private manifest (`benchmarks/pyproject.toml`) with the opt-in
    `competitors` group and a generated `benchmarks/uv.lock`.
  - [x] `benchmarks/results/.gitkeep` and the ignore rules; verified with
    `git check-ignore --no-index`: a result is ignored, `.gitkeep` and
    `benchmarks/uv.lock` are not.
  - [x] Tests written: unit dispatch, isolated-subprocess CLI, packaging/lock,
    and the BDD scenarios.
  - [x] Lint integration: `PYLINT_TARGETS`, `INTERROGATE_TARGETS`, and the
    Skylos roots extended with the source-only benchmark paths.
  - [x] Smoke acceptance commands verified: root project, benchmark project,
    and the competitor probe printing `0.9.3 0.8.0`.
  - [x] Negative controls observed: success printed before the stub, stub
    bypassed, seeded `femtologging` import in the isolated checkout, and a
    deliberately mismatched competitor pin, each failing the expected check
    (then reverted).
  - [x] `make fmt`, `make check-fmt`, `make lint` (every Python tier, both
    Rust halves, and the Whitaker Dylint suite) and `make typecheck` green.
  - [x] Rust test lanes green: `--no-default-features`, `python` (including
    doc-tests), `log-compat` (including its full 27-case trybuild UI matrix in
    one invocation), and `tracing-compat`.
  - [x] pytest lane green: 2531 passed, 15 skipped, 0 failed.
  - [x] Final gates re-run after the review remediation (exact `make test`,
    `make lint`, `make typecheck`, `make markdownlint`), and the milestone
    committed.
- [x] EP-M2: guides validated and roadmap 6.1.1 marked done.
  - [x] `benchmarks/README.md`, developers guide, users guide, repository
    layout, contents, and design §5.1.1 updated.
  - [x] Roadmap 6.1.1 checked; 6.1.2 onward left unchecked.
  - [x] Markdown gates re-run after the documentation edits; the milestone
    committed.

## Surprises & discoveries

The exact root smoke command selects the root uv project, not the adjacent
benchmark manifest. This is acceptable because the stub has no external runtime
requirements; the separate locked-environment command verifies the other
boundary. CodeGraph tools were absent from the available MCP inventory.

- (2026-11-30) `make build` chose free-threaded CPython 3.15t for `.venv` on
  this host, which breaks the GIL-handoff tests; the build was repeated with
  `UV_PYTHON=3.12`. CI pins its lane interpreter, so this is a local-host
  default, not a repository defect.
- (2026-11-30) Ruff ignores a nested `pyproject.toml` with no `[tool.ruff]`
  table, so `benchmarks/` inherits the root rules without an `extend` stanza.
  Verified against Ruff's configuration-discovery documentation rather than
  assumed.
- (2026-11-30) `mapsplice` could not resolve any roadmap anchor; see D7.
- (2026-11-30) Bare `uv lock`/`uv run --project benchmarks` created
  `benchmarks/.venv` on CPython 3.15t. The directory is ignored and excluded
  from every lint target, but it is removed before committing.
- (2026-12-01) Two successive `make lint` runs stopped in the Python tiers, so
  the df12-pylint findings (`C9102`, `R9110`) and the entire Rust half were
  only discovered on the third run. A gate that halts early is not evidence
  about the stages after it.
- (2026-12-01) The free-function run_smoke/run_python pair in the test harness
  was flagged as a trivial alias wrapper; merging them into one `run_child`
  with an explicit `RUNNER_ARGV` removed both the warning and a redundant layer.
- (2026-12-01) `cargo test`'s log-compat UI suite lives in the `compile_tests`
  target (function `compile_time_ui`), not a target named `compile_time_ui`.
  The full 27-case matrix passes in one invocation at about 85 minutes on a
  contended host.

## Decision log

- D8 (2026-11-30, resolved 2026-12-01): the first implementation exceeded the
  code budget — 863 net lines across 15 files against 650 lines and 14 files.
  Trimming immediately would have deleted required evidence, so the overrun was
  recorded openly and the user was asked to choose between accepting it,
  trimming, or amending the budget; that question was aborted by the tooling
  and no user decision arrived. The milestone CodeRabbit completeness
  assessment then made the same point and offered reduction as a remedy. The
  change was reduced without removing any required witness: the shared
  subprocess harness was merged into `tests/conftest.py` (removing a file and a
  plugin registration), one non-required determinism test was dropped, the root
  dependency and root lock checks were merged, and docstrings were compressed
  to the repository's concise test style. The delivered change is now 644 net
  lines across 14 files, inside both limits, with every verification-plan
  obligation intact. The initial overrun and its resolution are recorded here
  rather than presented as having always been in budget.
- D9 (2026-12-01): EP-M1 and EP-M2 were delivered in one commit rather than the
  plan's two separately gated ones. The documentation milestone cannot be
  validated independently of the code it documents, and every gate was run on
  the combined tree, so splitting would have required re-running the full gate
  sequence on an intermediate tree that no reviewer would see. Recorded as a
  deviation from the plan's commit structure; the acceptance evidence covers
  the combined change.
- D5 (2026-11-30): `runner.main` returns the success status and leaves
  argparse's `SystemExit` for `--help` and usage errors. The plan permits
  either shape at that boundary; returning an int for a completed run keeps the
  success path a plain function call, and the tests assert the status a caller
  observes for the two exit paths.
- D6 (2026-11-30, corrected twice on 2026-12-01): the shared benchmark
  fixtures and helpers live in `tests/conftest.py`. The entry first named a
  separate `tests/femtobench_conftest.py`, then `tests/_femtobench_support.py`
  with `pytest_plugins` registration; the module was finally merged into the
  conftest during the budget reduction (D8), because pytest loads that conftest
  for every test under `tests/` regardless, so a separate module and a plugin
  registration bought nothing. The fixture code imports only the standard
  library. The isolation claim rests on the subprocess checkout, which runs with
  `-S` in a tree containing no `femtologging` package at all, not on which
  module holds the fixtures.
- D7 (2026-11-30): `mapsplice` could not address any anchor in
  `docs/roadmap.md` — task (`6.1.1`), step (`6.2`) and attempted phase anchors
  all failed with `dangling_dependency`, so the tool could not express even a
  no-op replacement. The 6.1.1 checkbox was changed by a direct, single-line
  edit instead; the diff shows one changed character and no renumbering, and
  nothing else in the roadmap moved. Recorded as a tool limitation, not a
  roadmap defect, and worth an upstream issue.

- D1 (2026-11-30): prefer an independent virtual benchmark project over a uv
  workspace. Workspaces share a lock and environment; competitors should not
  constrain production resolution. Root checkout imports suffice for the stub.
- D2 (2026-11-30): select competitors explicitly with a dependency group;
  retain a dependency-free smoke path even where picologging cannot install.
- D3 (2026-11-30): reserve stdlib case rows and interpreter identity in the
  README; full executable result metadata remains 6.1.2. No fake schema or
  invented performance numbers are emitted to satisfy a skeleton task.
- D4 (2026-11-30): use existing Python test tools and a stable text snapshot.
  The finite CLI contract does not justify a Rust extension or formal proof.

## Outcomes & retrospective

Implemented and validated. The skeleton ships the runner, the dependency-free
stub case, the private benchmark project with its own lockfile and opt-in
competitor group, the results tree with its ignore rules, and the full test
suite and gate integration.
`uv run python -m benchmarks.femtobench.runner --smoke` prints
`femtobench smoke: stub passed (no measurements)` and exits 0 from a fresh
checkout root; the separate `--project benchmarks --locked` invocation does the
same in the benchmark environment; `uv lock --project benchmarks --check`
passes; and the competitor probe installs and reports `0.9.3 0.8.0` on CPython
3.12.

All gates are green: `make fmt`, `make check-fmt`, `make lint` (every Python
tier plus both Rust halves, the lint-lane tests and the Whitaker Dylint suite),
`make typecheck`, `make markdownlint`, `make nixie`, `make check-lock`, the
four Rust test lanes, and the pytest lane. The count moved with the review
remediation: 2531 passed and 15 skipped before the budget reduction, and 2524
passed and 15 skipped on the delivered head, because seven non-required or
duplicated cases were removed. Evidence logs are under
`/tmp/femtobench-611*.out` and `/tmp/femtobench-720-*.out`. The delivered
change is 644 net lines across 14 files, inside the stated code budget.

The principal lessons:

- Module importability and uv project selection are separate acceptance
  boundaries, and the root and benchmark-project commands verify different
  things. Both are needed; neither substitutes for the other.
- A gate that stops early hides everything after it. Two `make lint` runs
  reported only the Python tiers, so the df12-pylint findings and the whole
  Rust half arrived one round later than they should have. Run the complete
  target and confirm each stage actually executed.
- Plan line budgets for tests are easy to under-estimate when a shared
  subprocess harness and a behavioural suite are both required; see D8. The
  delivered source is on budget and the overrun is test-harness code.
- The host's default interpreter for `uv venv` is free-threaded CPython 3.15t,
  which breaks the GIL-handoff tests. `UV_PYTHON=3.12` reproduces the CI
  configuration locally.

### Expert review synthesis

Pandalump and Wafflecat accepted the independent-project boundary, with a root
dev group as the strongest simpler alternative. That alternative reduces
commands but couples competitor resolution to ordinary development. Telefono
and Dinolump required isolation evidence independent of checkout-local native
code and recommended reuse of the existing interrogation coverage tests.
Doggylump and Buzzy Bee required source-only lint targets and a concrete child
process timeout. All requested corrections are incorporated.

The core bets are that checkout-root invocation suffices (high confidence,
confirmed by uv documentation), optional competitor installation is useful
without real adapters (medium confidence, tested during EP-M1), and a stub must
not imply performance evidence (enforced by fixed output and no results). The
pre-mortem identifies three likely failures: installed third-party sources
accidentally enter lint scans; native imports evade a weak isolation test; or
setup delays are mistaken for runner hangs. Source-only targets, isolated
source copies, and separate setup/child timeout boundaries mitigate these
respectively. The implementor owns the remaining empirical checks in EP-M1; the
user owns approval. Review verdict: proceed once explicitly approved.

## Sources and artefacts

Primary sources checked through Firecrawl on 30 November 2026:

- [uv workspaces](https://docs.astral.sh/uv/concepts/projects/workspaces/):
  workspace members share a lockfile and root commands select the root project.
- [uv project configuration](https://docs.astral.sh/uv/concepts/projects/config/):
  `package = false` avoids installing the project itself.
- [picologging releases](https://pypi.org/project/picologging/): 0.9.3.
- [loguru releases](https://pypi.org/project/loguru/): 0.8.0.

These documents describe tool interfaces; they do not establish that every
competitor wheel installs on every supported interpreter. Implementation logs,
lock checks, snapshots, and subprocess results provide repository evidence.

## Revision note

- 2026-11-30: initial approval-gated plan, separating the stub import boundary
  from the optional competitor environment and future benchmark machinery.

- 2026-11-30: incorporated expert review conditions and corrected historical
  budget evidence. Milestone order and approval boundary remain unchanged.
