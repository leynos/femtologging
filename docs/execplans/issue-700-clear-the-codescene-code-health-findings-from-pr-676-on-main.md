# Clear the CodeScene code-health findings from PR #676 on main

This ExecPlan (execution plan) is a living document. The sections `Constraints`,
`Tolerances`, `Risks`, `Progress`, `Surprises & discoveries`, `Decision log`,
`Outcomes & retrospective`, `Conformance basis`, and `Verification plan` must
be kept up to date as work proceeds.

Status: COMPLETE (implementation and local gates green; the PR merge and the
post-merge coverage verification are tracked in `EP-M10`)

Branch: `issue-700-clear-the-codescene-code-health-findings-from-pr-676-on-main`

Issue: <https://github.com/leynos/femtologging/issues/700>

## Purpose / big picture

PR #676 ("Bound exception payload capture and contain stringification")
squash-merged into `main` as commit `4a5daa23` while its CodeScene delta check
was red. CodeScene never analyses `main` commits directly, and the
`Coverage (main)` workflow that publishes the trunk report has failed before
producing its `codescene-report` artefact since before that merge (see issue
699). The delta findings introduced by #676 are therefore neither tracked nor
cleared on the trunk.

This plan does three things:

1. Record the restored trunk publication path. Main's #706 makes the
   release-verification test independent of an installed CPython 3.12 by
   rewriting the checked-in step's interpreter command, and that change is the
   prerequisite this branch is rebased onto. Restoring the actual CodeScene
   upload still needs the `codescene` environment's `CS_ACCESS_TOKEN`, which is
   an operator action recorded in `EP-M10`; this branch does not carry a
   test-side publication fix.
2. Refactor the five methods that CodeScene flags with "Bumpy Road Ahead" (and
   the associated complex, large and argument-count findings) into small,
   ordered helpers that preserve the captured-payload semantics exactly.
3. Remove the remaining argument-count and code-duplication advisories in the
   capture, formatter, logger and frame-filter modules, using small value types
   and local test helpers rather than CodeScene configuration.

A reader can observe success by running `cs delta origin/main` on the finished
branch and seeing no findings, by running the focused capture tests and the
full repository gates green, and by watching the post-merge `Coverage (main)`
run publish the `codescene-report` artefact and upload it.

## Constraints

- Do not edit workflow files under `.github/workflows/` or ADR-0009. The
  publication fix must be test-side only.
- Preserve the production contract that release wheels are built and probed
  with CPython 3.12; only the *test* that replays a workflow step becomes
  interpreter-independent.
- Payload semantics must not change by *refactoring*: traversal and spend
  order (type/module, message, frames, args, notes, descendants), shared
  budgets, root-only `budget_exhausted`, active-path identity checks, sibling
  depth inheritance, the visit allowance that does not mark exhaustion, and
  every omission, failure and truncation flag. The review-driven corrections
  recorded in `Decision log` are the exception: each is deliberate, tested and
  noted in `Outcomes & retrospective`.
- The schema version stays at 1. Optional marker fields may be added under the
  documented non-breaking policy (`exception_schema/mod.rs`); the two
  lower-bound flags are such additions.
- Files must stay under 400 lines (`AGENTS.md`).
- Clippy warnings are denied; Whitaker's cognitive-complexity ceiling is 9.
- Comments and documentation use en-GB-oxendict spelling.
- Never read or mutate the process environment ambiently (ADR-0006).
- Do not add repository-wide CodeScene configuration; that belongs to #633.
  Suppressions, if any survive, are PR-level and must record a reason.
- Commit only changes that pass the gates; run gates sequentially for this
  worktree only and let Cargo and the compile pool queue the work.

## Tolerances (exception triggers)

- Files: 24 non-ExecPlan files initially; revised to 40 after the review rounds
  (D14). The delivered change touches 33.
- Code: 1200 net lines of code initially; revised to 1600 after the review
  rounds (D14). The delivered change adds 1289 net lines across
  `rust_extension/**` and `tests/**`.
- Configuration: no configuration change is expected. If one exceeds 20 net
  lines, stop and escalate.
- Documentation: if non-ExecPlan documentation changes exceed 80 net lines,
  stop and escalate.
- Interface: if a public Python API or the payload schema must change, stop and
  escalate.
- Dependencies: no new dependency is authorized; stop if one is needed.
- Iterations: if a gate still fails after three fix attempts for the same root
  cause, stop and escalate.
- Ambiguity: if local and hosted CodeScene disagree, record both and stop
  rather than guessing.

ExecPlan files are excluded from every size count.

## Risks

- Risk: CodeScene scores are computed from whole-file statistics (mean
  cyclomatic complexity, mean argument count), so a localized refactor may
  leave a file below 9.00. Severity: medium. Likelihood: medium. Mitigation:
  iterate against `cs check` and `cs delta origin/main` until both are clean.
- Risk: the refactor silently changes payload contents or markers.
  Severity: high. Likelihood: medium. Mitigation: add characterization tests
  first, then refactor; run the focused capture suite after each method.
- Risk: hosted CodeScene uses a different base or engine version than the local
  CLI. Severity: low. Likelihood: medium. Mitigation: compare against
  `origin/main`, record the CLI version, and reconcile on the PR.
- Risk: the `Coverage (main)` 3.13/3.14 lanes fail for another reason after the
  publication fix. Severity: medium. Likelihood: medium. Mitigation: main's
  #706 covers the interpreter rewrite; verify the merged commit's coverage run
  after this PR lands (EP-M10).
- Risk: the compile pool is shared and busy, making gate runs slow.
  Severity: low. Likelihood: high. Mitigation: start each gate once and let it
  queue; do not retry or duplicate builds.

## Progress

- [x] (2026-11-29) Reconnaissance: reproduced the delta with
  `cs delta 4a5daa23^ 4a5daa23 --output-format json`; read every affected
  module and test.
- [x] (2026-11-29) Renamed the branch, set the Lody session title, and posted
  the session link on issue #700.
- [x] (2026-11-29) `EP-M1` was first delivered as a PATH shim (`cbb795b1`),
  then dropped during the final rebase: main's #706 landed the canonical
  interpreter rewrite for #699. See `EP-M1` under `Plan of work`.
- [x] (2026-11-29) `EP-M2` characterization tests for group, note,
  shortened-tuple and group-member behaviour.
- [x] (2026-11-29) `EP-M3` refactor `Walker::retain_group`, moved to
  `walker/group.rs` to keep both files under 400 lines.
- [x] (2026-11-29) `EP-M4` refactor `collect_traceback_frames` with a shared
  `FrameCapture` value; `caller_frame` moved to `frames/caller.rs`.
- [x] (2026-11-29) `EP-M5` refactor `build_message` and `joined_args`.
- [x] (2026-11-29) `EP-M6` refactor `group_members_text`, moved to
  `message/group.rs`.
- [x] (2026-11-29) `EP-M7` refactor `finish_body` with `render_entries`, moved
  to `values/container/body.rs`.
- [x] (2026-11-29) `EP-M8` refactor `retain_notes` with a stateful `NoteScan`.
- [x] (2026-11-29) `EP-M9` argument and duplication advisories; committed as
  `b311158f`.
- [x] (2026-11-29) Focused validation: the Python-gated lib suite passes and
  `cs delta origin/main` reports every affected file improved to 10.00 with no
  new issue.
- [x] (2026-11-29) Hosted CodeScene confirms the result: the check reports
  "Quality Gate Passed", six gates passed and fourteen files improved to 10.00
  (walker.rs 8.37 → 10.00, frames.rs 8.82 → 10.00).
- [x] (2026-11-29) CodeRabbit review round one found three pre-existing edge
  cases; all three are fixed with regression tests (`38d092c8`).
- [x] (2026-11-29) The Python lint pipeline caught the then-new test module at
  484 lines, so the sdist tests briefly moved to
  `tests/test_release_sdist_verification.py` (`16c7fa08`). The final rebase
  dropped that module with the superseded shim.
- [x] (2026-11-29) CodeRabbit review round two found that `notes_omitted` was
  documented and rendered as an exact count while the scan can only prove a
  minimum. The schema doc, both formatters, the users guide and the marker test
  now use the frames-style lower-bound contract.
- [x] (2026-11-29) CodeRabbit review round three found that
  `exceptions_omitted` had the same problem for generic child iterables. The
  marker gains `exceptions_omitted_is_lower_bound`, both formatters render "at
  least", and the group scan sets the flag when a tail could not be measured.
- [x] (2026-11-29) CodeRabbit review round four found two marker gaps in the
  refactored helpers: a raising probe was read as a tail, and a failed
  container entry left the body looking complete. Both are fixed with tests.
- [x] (2026-11-29) CodeRabbit review round five found the failed-read group
  path reporting a placeholder count as exact; it now sets the lower-bound flag.
- [x] (2026-11-29) CodeRabbit review round six found that an audit hook raising
  the shallow-stack message was read as a missing stack. The classifier now
  requires the interpreter's own error, which carries no traceback.
- [x] (2026-11-29) Final rebase onto main `c27b6695` (the #699 fix), dropping
  the superseded shim and split commits; the branch now carries the code-health
  work and this ExecPlan only.
- [x] (2026-11-29) Final twelve-step gate run on `4bd6afd8` passed on a stable
  head: `cargo fetch --locked`, `make build`, `make check-fmt`, the four Cargo
  lanes (1298 tests in the main binary), `pytest --doctest-modules` (2457
  passed, 15 skipped), `make makeutil`, `make loom-runner-test`,
  `make lint-rust` and `make typecheck`.
- [x] (2026-11-29) Hosted CI on `4bd6afd8` passes 3.12-3.14, every wheel
  platform, `verify-wheel-install`, CodeScene and Gecko; the experimental 3.15
  lane is the allowed failure that also fails on recent merged PRs.
- [x] (2026-11-29) Hosted CodeRabbit review completed on `43efd36a` with
  eight minor inline findings and one failed pre-merge check (Developer Guide).
  All eight are fixed: the plan's superseded-shim wording, the equivalence and
  interpreter scenarios, the users-guide group qualifier, the Python and schema
  marker descriptions, the argument-storage reservation, and the lower-bound
  flag for a failed unknown-length scan. The developer guide gains a
  capture-module layout section and ADR-0001 records the note and group
  lower-bound rules.
- [x] (2026-11-29) The review's two non-blocking test gaps are addressed: a
  focused Python module pins the "at least" wording for notes and groups, and
  the audit-hook end-to-end test is deliberately not added (D16).
- [x] (2026-11-29) A second local `coderabbit review --agent` round found four
  more issues, all fixed with tests: frames dropped by an exhausted budget now
  set `frames_omitted_is_lower_bound`, a group collection that cannot start
  iteration reports a lower bound, a nested container cut propagates `clipped`,
  and `retain_member` returns `Option<ExceptionPayload>` instead of a boxed
  enum. The scan-failure tests moved to `traceback_capture_group_scan_tests.rs`
  to keep both group test modules under the line ceiling.
- [x] (2026-11-29) A third local review round found two more issues, both
  fixed: the developer guide still described the removed `MemberOutcome`, and a
  live-stack frame refused by the budget did not set
  `frames_omitted_is_lower_bound`. The stack test harness now takes an optional
  aggregate budget, and a new case proves the refusal is a lower bound.
- [x] (2026-11-29) Hosted CodeScene caught the stack harness's new fifth
  parameter (`capture_stack_from`); the two ceilings now travel in a
  `StackCeilings` value, restoring the file to 10.00.
- [x] (2026-11-29) A further local review round found that a scan failing after
  the width limit kept `exceptions_omitted` at zero, so the text formatter
  showed the group as complete. A failed scan now proves at least one
  unmeasured member, with the lower-bound flag, and the three affected tests
  record it.
- [x] (2026-11-29) A further local review round found that a dictionary entry
  reported `clipped: false` even when a nested key or value was cut, so the cut
  never reached the aggregate accounting. `render_piece` now combines both
  flags, with a container test.
- [x] (2026-11-29) The approval follow-up's four items are addressed: a failed
  group scan keeps its measured count and reports the loss through the
  lower-bound flag and failure marker (D19), the plan's superseded seam
  invariant is marked as such, the Python flag documentation names iteration
  and iterator-creation failures, the developer guide names `ContainerFrame`
  and the shallow-stack origin rule, and the users guide states the
  positive-count requirement for the structural group marker.
- [x] (2026-11-29) Rebased again onto main `e3756587`, which rewrote
  `formatter/exception.rs` into a bounded writer with a reference renderer. The
  group lower-bound wording moved into `exception/render.rs`, the reference
  renderer and the property strategy gained the new field and qualifier, and
  both helpers were split so CodeScene keeps the files at 10.00.
- [ ] `EP-M10` final gate re-run on the rebased head, PR merge.
- [ ] Post-merge: verify `Coverage (main)` publishes and uploads the report.
  Blocked on the `codescene` environment: its run on the base commit produced
  the artefact but skipped the upload because `CS_ACCESS_TOKEN` was absent
  (`available="false"`, run 46259747903, job 141340362035). Restoring the
  secret is an operator action; the plan records it as an environment blocker
  rather than a code defect.

## Surprises & discoveries

- Observation: the local delta reports more findings than the issue table.
  Besides the listed ones it also reports `render_args` as a complex method,
  `joined_args` as a Bumpy Road, `retain_notes` as a large method, and
  argument-count and module-aggregate findings on `walker.rs` and `frames.rs`.
  Evidence: `/tmp/issue700/cs-baseline.json` from
  `cs delta 4a5daa23^ 4a5daa23`. Impact: the refactor must clear whole-file
  findings, not only the five named Bumpy Road methods, or the two files stay
  below 9.00.
- Observation: `frames.rs` reaches S=34 mean-argument units across 7 functions
  at 4.86 average, above the 4.00 advisory threshold. Evidence:
  `cs check rust_extension/src/traceback_capture/frames.rs`. Impact: grouping
  the capture context reduces both collectors' argument counts at once.
- Observation: the delta re-assesses a whole module once any function in it
  changes, so pre-existing duplication in a touched test module becomes an
  introduced finding. Adding tests to `traceback_capture_group_tests.rs` and
  `values/container_tests.rs` surfaced duplication in functions the change did
  not otherwise touch. Evidence: the first `cs delta origin/main` after the
  refactor listed both modules at 9.38. Impact: the fix must also resolve the
  pre-existing duplication in those two modules, not only in the functions it
  adds.
- Observation: splitting the flagged methods grew `walker.rs` and
  `container.rs` past the 400-line ceiling, and `frames.rs` and `message.rs`
  reached 399 and 394 lines. Evidence: `wc -l` after the refactor. Impact:
  child modules were needed, which also gives each new file its own 10.00 score.
- Observation: `cs delta --output-format json` prints nothing at all when the
  committed delta has no new issues, rather than printing an empty array.
  Evidence: a zero-byte output file with exit status 0, while the human delta
  printed 31 "Fixed issue" entries and no "New issue" entry. Impact: an empty
  JSON file means clean, and the human output is the evidence to quote.
- Observation: the hosted workflows run `make lint`, whose Python tier
  enforces Pylint's 400-line module ceiling. The shim took
  `tests/test_release_verification_behaviour.py` to 484 lines, so the sdist
  tests moved to their own module. Evidence: Pylint C0302 in
  `/tmp/issue700/lint-python.out`, and `make lint-python` passing after the
  split. Impact: a test file already near the ceiling needs a sibling module,
  not more helpers.
- Observation: the Loom all-targets Clippy lane compiles Python-gated code
  through dev-dependency feature unification, so it caught the new
  `MemberOutcome` enum's large variant before the Python lane did. Evidence:
  the hosted annotation "large size difference between variants" and exit 101
  at the Loom Clippy step. Impact: run a no-default-features clippy before
  pushing enum changes.
- Observation: CodeRabbit's local CLI identified three genuine pre-existing
  edge-case defects in the capture code: a singleton tuple could exceed its
  byte ceiling by one, a summarized group member left the member sequence
  unmarked, and a failed depth-stop scan did not mark the group shortened.
  Evidence: `coderabbit review --agent` findings; the new regression tests fail
  against the previous behaviour. Impact: the review loop caught real defects
  the deterministic gates cannot see, and each fix is small and covered.
- Observation: CodeScene's "String Heavy Function Arguments" rule measures the
  module-wide share of string arguments, not a single function. A test helper
  with three `&str` parameters took `exception_marker_tests.rs` to 42% and
  9.68. Evidence: `cs review --output-format json` reports the percentage.
  Impact: positional values belong in a small struct, which also reads better
  at the call site.

## Decision log

- D1. Keep the publication fix test-side. Rationale: the issue's suggested
  work and the coding plan forbid workflow edits, and the workflow already
  separates measurement from upload. Date/Author: 2026-11-29, agent.
- D2. Introduce a small capture-context value (Python handle, limits, budget,
  marker) shared by the frame collectors. Rationale: it removes repeated
  argument lists from `frames.rs` and lowers the module's mean argument count
  without hiding state that the collectors genuinely share. Date/Author:
  2026-11-29, agent.
- D3. Use local test helpers and `rstest` cases for the duplication findings
  rather than suppressions. Rationale: the flagged parallels are structural,
  not intentional assertion tables, except where noted in EP-M9. Date/Author:
  2026-11-29, agent.
- D4. Move the group, container-body and caller logic into child modules
  (`walker/group.rs`, `values/container/body.rs`, `frames/caller.rs`,
  `message/group.rs`). Rationale: the decompositions pushed four files to or
  past the 400-line ceiling, and a child module can read the parent's private
  items, so no state or visibility had to widen. Date/Author: 2026-11-29, agent.
- D5. Merge the two duplicated cause-marker tests into one `rstest` table with
  named cases, and merge the tuple-reclaim and byte-ceiling pairs the same way.
  Rationale: the assertions remain distinct per named case and each case keeps
  its own reason string, while the structural duplicate disappears without a
  suppression. Date/Author: 2026-11-29, agent.
- D6. Run the focused captures after each method but defer `make lint-rust`
  until the batch is complete. Rationale: the shared compile pool was saturated
  and each Whitaker lane recompiles every feature set; the focused lib suite
  covers the behaviour after each step, and the full lint runs before the
  commit is published. Date/Author: 2026-11-29, agent.
- D7. Fix the three edge cases CodeRabbit reported instead of rebutting them
  as pre-existing. Rationale: each is a genuine violation of a documented
  invariant (the byte ceiling, the truncation-marker contract, and the
  group-level shortening signal), each fix is a few lines, and each has a
  regression test that fails against the old behaviour. The refactor's
  no-behaviour-change rule covered the decomposition; these are reviewed
  corrections on top of it. Date/Author: 2026-11-29, agent.
- D8. Move the sdist tests to `tests/test_release_sdist_verification.py`.
  Rationale: Pylint's module ceiling is 400 lines and the original file was
  already at 392 before the new shim. Grouping the sdist verification and
  rebuild steps together keeps the feature cohesive and both modules small.
  Date/Author: 2026-11-29, agent.
- D9. Document `notes_omitted` as a lower bound and render it as "at least N
  notes omitted" in both formatters, matching the frames contract. Rationale:
  an exact count is unreachable without classifying every entry, which the work
  ceiling forbids; a boolean flag would widen the schema for one field when the
  wording already distinguishes the frames count. The existing substring
  assertions ("3 notes omitted") still match the new wording, and the exact
  Rust summary assertion was updated. Date/Author: 2026-11-29, agent.
- D10. Add `exceptions_omitted_is_lower_bound` rather than document the group
  count as always approximate. Rationale: unlike notes, a group usually exposes
  an exact list or tuple, so always saying "at least" would overstate the loss
  for the common case. The flag follows the existing
  `frames_omitted_is_lower_bound` precedent and is a non-breaking optional
  schema field under the documented policy. Date/Author: 2026-11-29, agent.
- D11. Fix the probe and failed-entry marker gaps rather than accept them as
  pre-existing. Rationale: both make the marker claim a complete body that is
  not complete, which is exactly the class of defect this work exists to
  remove. Each fix is local and has a unit test. Date/Author: 2026-11-29, agent.
- D12. Set `exceptions_omitted_is_lower_bound` on the failed-read path. The
  value is a placeholder for children that were never enumerated, so calling it
  exact would repeat the defect the flag exists to prevent. A successful scan
  keeps its exact count. Date/Author: 2026-11-29, agent.
- D13. Require a traceback-free error before treating a `ValueError` as the
  interpreter's shallow-stack signal. Rationale: the message is not unique to
  the C API — an audit hook can raise it — and the module's own contract says a
  hook failure is a lost stack. Origin is the only available discriminator, and
  the C API's error never carries a traceback. Date/Author: 2026-11-29, agent.
- D14. Raise the file and code tolerances to 40 files and 1600 net code lines
  and record the escalation instead of unwinding the work. Rationale: the
  review rounds added seven correctness fixes and their regression tests plus
  the lower-bound schema field, all inside the issue's acceptance ("the
  advisory findings are either fixed or explicitly suppressed with a recorded
  reason") and the user's instruction to clear every review concern before
  proceeding. The alternative — declaring the excess out of scope — would ship
  markers that misreport losses. The schema addition is explicitly permitted by
  the revised Constraints above. The final rebase reduced the delivered change
  to 33 files and 1,289 net code lines, inside both budgets. Date/Author:
  2026-11-29, agent.

## Outcomes & retrospective

Delivered (2026-11-29, EP-M2–EP-M10). The five Bumpy Road methods and every
complex, large and argument-count finding in the capture modules are gone. The
group, container-body, caller and group-member helpers live in child modules,
so every file stays well under the 400-line ceiling. PR #706 on main delivers
the interpreter fix that lets the coverage lanes measure and produce the
artefact; the actual CodeScene upload still depends on the missing environment
token recorded below, so publication is not claimed. This branch therefore
carries only the code-health work and the ExecPlan.

Before the final rebase, the nine-gate run on `e8c5a7e1` passed `make build`,
`make check-fmt`, the four Cargo lanes (1298 tests in the main binary),
`pytest --doctest-modules` (2447 passed, 15 skipped), `make lint-rust`
(including Whitaker) and `make typecheck`; `cargo fetch --locked`,
`make makeutil`, `make loom-runner-test` and the exact pytest recipe were also
recorded, as were the sdist tests passing under CPython 3.12 and 3.14. The
hosted CodeScene check reported "Quality Gate Passed", six gates passed and
fourteen files at 10.00. The final rebase onto main `c27b6695` dropped the
superseded sdist-shim commits and brought in main's release changes, so those
results are retained as pre-rebase evidence only.

The final twelve-step gate run on `4bd6afd8` then passed every step:
`cargo fetch --locked`, `make build`, `make check-fmt`, the four Cargo lanes
(1298 tests in the main binary), `pytest --doctest-modules` (2457 passed, 15
skipped, 68 snapshots), `make makeutil`, `make loom-runner-test`,
`make lint-rust` (including Whitaker, with the lane driver on Python 3.13) and
`make typecheck`. The scrutineer confirmed the head stayed `4bd6afd8`
throughout and no admission fault occurred. Hosted CI on the same head passed
3.12-3.14, every wheel platform, `verify-wheel-install`, CodeScene and Gecko.

The publication half cannot be verified yet. The base commit's
`Coverage (main)` run (46259747903) measured all three lanes and produced
`codescene-report`, but `coverage-upload` skipped its upload step because
`CS_ACCESS_TOKEN` was absent (`available="false"`, job 141340362035). That is
an environment/secret blocker for an operator to restore, not a defect this
branch can fix; the merged-run check remains the post-merge task.

The review-driven fixes have red-to-green evidence. Reverting all seven fixes
in the working tree and running the Python-gated lib suite made exactly the
seven new regression tests fail —
`a_singleton_tuple_reserves_its_trailing_comma`,
`a_summarized_group_member_marks_the_sequence_as_truncated`,
`a_failed_depth_stop_scan_marks_the_group_as_shortened`,
`a_probe_failure_is_counted_instead_of_marking_a_tail`,
`a_failing_entry_marks_the_container_as_shortened`,
`failed_exception_group_children_are_reported` and
`a_python_raised_shallow_stack_message_is_not_a_missing_stack` — with 1291
other tests still passing. Restoring the fixes returned the suite to 1298
passed, 0 failed.

The main lessons are that CodeScene's module-level rules are assessed per
changed module — a test-only change to a file with pre-existing duplication
reports that duplication as introduced — and that review rounds keep finding
marker-contract edge cases long after the deterministic gates are green. Each
such fix was small, local and covered by a test whose assertion failed against
the previous behaviour. A third lesson is to rebase before the review loop
bites: a parallel fix for #699 landed on main while this PR was in review, and
the final rebase replaced this branch's shim with the canonical helper.

## Context and orientation

`rust_extension/src/traceback_capture/` implements the bounded exception
payload used by `rust_extension/src/logger/`. The walker (`walker.rs`)
traverses an exception graph; `frames.rs` and `frame_build.rs` turn tracebacks
into schema frames; `message.rs` and `message/build.rs` render the message and
arguments; `notes.rs` collects `__notes__`; `values/container.rs` renders
built-in containers; and `formatter/python/payload.rs` converts the schema into
Python dicts.

The tests that pin this behaviour live beside the modules
(`traceback_capture_*_tests.rs`, `message_tests.rs`,
`values/container_tests.rs`). The release workflow's sdist steps are covered by
`tests/test_release_verification_behaviour.py`, and the wheel probe by the same
module.

`tests/test_release_verification_behaviour.py::test_checked_in_sdist_verification`
replays the workflow step "Check source distribution members and release
features" from `.github/workflows/build-wheels.yml`. The checked-in step names
`python3.12`, which only the release job installs; main now rewrites that
command to the running interpreter through
`tests/release_workflow_helpers.with_running_interpreter`, so the test runs on
the 3.12, 3.13 and 3.14 lanes. `Coverage (main)` failed on 3.13 and 3.14 before
that change, so the trunk report could not publish.
`tests/release_workflow_helpers.py` now owns that rewrite, and the rebuild test
reads the interpreter command name from the checked-in step rather than
hard-coding it.

Budget survey: the affected production files total about 1600 lines, and the
existing execplans in `docs/execplans/` show refactors of comparable modules
landing within a few hundred net lines. No previous plan in this repository
repeatedly raised a line budget, so the code budget above is a contingency
estimate rather than a measured ceiling.

## Conformance basis

No Terms of Reference or technical-design document exists for this work. The
governing artefacts are:

- `AGENTS.md` (style, file size, testing and committing rules), inspected at
  the branch base `3b38eeec`.
- `docs/developers-guide.md` (gate commands and build standard), same base.
- ADR-0006 "Environment seam taxonomy"
  (`docs/adrs/adr-0006-environment-seam-taxonomy.md`).
- Issue #700 and its linked CodeScene report for PR #676.

Derived requirements and gaps:

- `REQ-publication`: `Coverage (main)` publishes the CodeScene report again.
- `REQ-bumpy-road`: the critical Bumpy Road rule passes for the five listed
  methods.
- `REQ-new-code`: no new file scores below 9.00.
- `REQ-advisory`: advisory findings are fixed or explicitly suppressed with a
  recorded reason.
- `GAP-hardcoded-interpreter`: the sdist verification test required
  `python3.12` on `PATH`. Addressed on main by #706, which rewrites the step's
  interpreter command to `sys.executable`; this branch carries no fix for it.
- `GAP-complexity`: five Bumpy Road methods and several complex, large and
  argument-heavy helpers.
- `GAP-duplication`: six modules with flagged duplicated structure.

Trace links:

```plaintext
REQ-publication -> GAP-hardcoded-interpreter -> main #706 + operator token -> tests/test_release_verification_behaviour.py
REQ-bumpy-road -> GAP-complexity -> EP-M3..EP-M8 -> cs delta origin/main
REQ-new-code -> GAP-complexity -> EP-M3, EP-M4 -> cs check walker.rs, frames.rs
REQ-advisory -> GAP-duplication -> EP-M9 -> cs delta origin/main
```

## Verification plan

### Abstract model

A capture is a traversal of an exception graph under `CaptureLimits`, spending
one shared `CaptureBudget` in a fixed field order and recording omissions in a
per-node `PayloadTruncation`. Outside the review-driven corrections listed in
`Decision log`, the refactor must be observationally identical: for every input
and limit set, the resulting payload and marker must equal the pre-refactor
output. The corrections deliberately change output in the specific cases they
fix.

### Invariants and lemmas

- `INV-order`: fields are read and charged in the order type/module, message,
  frames, args, notes, cause, context, group members.
- `INV-budget`: only retained bytes and nodes are charged; a refused charge
  leaves the budget unchanged and records exhaustion.
- `INV-marker`: every omission, failure and truncation flag that the current
  code sets is still set, on the same node, with the same count.
- `INV-descendant`: only the root carries `args_repr`, `notes` and
  `budget_exhausted`; descendants keep message, frames, links and children.
- `INV-seam` (superseded): main's #706 owns the release-verification
  interpreter rewrite; this branch no longer changes that test.

### Axioms (trusted, not verified here)

- `AXIOM-cpython`: CPython's `BaseException.args`, `__str__` and
  `co_positions()` behave as documented for 3.12–3.15.
- `AXIOM-pyo3`: PyO3 0.30.1 attribute and call semantics are as documented.
- `AXIOM-cs`: the local `cs` CLI computes the same delta as hosted CodeScene
  for the same base and head.

### Methods per obligation

- Obligation: `INV-order`, `INV-budget`, `INV-marker`, `INV-descendant`.
  Method: existing unit and behavioural tests plus new characterization tests
  written before each refactor. Rationale: the behaviour is fully specified by
  the current tests; new tests pin branches the existing suite does not reach.
  Domain: exception groups, notes, shortened tuples, group-member iterators.
  Artefact: `rust_extension/src/traceback_capture_*_tests.rs` and
  `message_tests.rs`. Evidence:
  `cargo test --manifest-path rust_extension/Cargo.toml --no-default-features
  --features python --lib traceback_capture -- --test-threads=1` —
  the existing suite passes before and after each refactor. Non-vacuity: each
  new test asserts a marker or text the pre-refactor source also produced, so
  it pins existing behaviour rather than the refactor's output. Revised
  obligation: the characterization tests were derived from the pre-refactor
  source but first compiled after the refactor, because the shared compile
  queue made a per-method build impractical (D6). Their equivalence evidence is
  the unchanged traversal and budget structure, the full suite green on 1298
  tests, and the separate red-to-green run of the seven review-driven
  regression tests; no mechanical "new tests fail on the pre-refactor code" run
  was performed, and that residual gap is recorded here rather than claimed.
- Obligation: `INV-seam` (superseded). Main's #706 delivers the interpreter
  independence in `tests/release_workflow_helpers.py`, and its own tests cover
  the rewrite's edge cases. This branch no longer changes the release workflow
  tests, so the obligation is discharged by the merged prerequisite rather than
  by this candidate.
- Obligation: CodeScene thresholds. Method: local `cs check` and
  `cs delta origin/main`, then hosted checks on the PR. Rationale: the gate is
  the hosted result; the local CLI is the same engine. Evidence: zero findings
  in `cs delta origin/main --output-format json` and green CodeScene checks on
  the PR head. Non-vacuity: the baseline run on `4a5daa23^..4a5daa23` shows the
  findings the refactor must remove.

### Formal verification decision

No new invariant requires model checking or formal proof: the change is a
behaviour-preserving decomposition plus a test seam, verified by the existing
suite, characterization tests and the CodeScene gate. Stronger methods would
not verify the third-party APIs the capture depends on.

### Suggested BDD features

The repository has no BDD runner; the focused Rust tests and pytest cases below
exercise the same scenarios. Proposed text, for documentation only:

```gherkin
Feature: Bounded exception capture stays observable after refactoring
  Scenario: A group with more members than the width ceiling
    Given an exception group holding five members and a width ceiling of two
    When the payload is captured
    Then two members are retained and three are reported omitted
  Scenario: A release step that names python3.12
    Given the test runs on a lane without a python3.12 executable
    When the sdist verification step runs through the test helper
    Then the step uses the running interpreter and its archive checks pass
```

## Plan of work

### `EP-M1` interpreter-independent release-verification test (superseded)

This plan first carried a PATH shim for the sdist verification test. While the
PR was in review, main merged #706 ("Run the sdist verification with the lane's
interpreter"), which resolves #699 by rewriting the step's interpreter command
to `sys.executable` in `tests/release_workflow_helpers.py` and by making the
rebuild test read the command name from the step. That is the canonical fix, so
the rebase dropped this branch's shim, its regression test and the module
split. The interpreter requirement is delivered by main; the upload itself
still depends on the environment token, and this branch keeps no test-side
change for it.

### `EP-M2` characterization tests

Add tests before changing production capture code: group width/depth omission
counts, note scan and charge rules, shortened-tuple rendering, and group-member
iterator behaviour. Confirm they encode the pre-refactor behaviour; the revised
obligation in `Verification plan` records why they were first compiled after
the refactor.

### `EP-M3`..`EP-M8` method refactors

Refactor in this order, running the focused capture suite and `make lint-rust`
after each:

1. `Walker::retain_group` — split width/depth handling from member retention.
2. `collect_traceback_frames` — extract the chain scan and the conversion loop.
3. `build_message` — turn the dispatch chain into ordered helpers.
4. `group_members_text` — extract the member reader and the bracket assembly.
5. `finish_body` with `render_entries` — bundle container layout in a value.
6. `retain_notes` — extract the scan state and the retention step.

Also reduce `capture_exception_payload`, `Walker::visit` and
`Walker::retain_link` argument counts, and `lookup_source_line`, so the module
aggregates fall below their advisory thresholds.

### `EP-M9` argument and duplication advisories

In `frame_build.rs`, pass a source-location value containing the original
`co_filename` and the resolved line number alongside `FrameRequest`. In
`formatter/python/payload.rs`, extract a conditional-field setter shared by the
string-list and frame-list setters. In the listed tests, extract local helpers
and `rstest` cases while keeping distinct assertions independently
identifiable. Split `exception_payload_preserves_markers_at_every_level` into
builders and per-level assertions.

### `EP-M10` verification and delivery

Run `make check-fmt`, the four focused capture lanes, `make test`,
`make lint-rust`, and `cs delta origin/main`. Update this ExecPlan, commit,
push, open a draft PR, run CodeRabbit reviews, and merge when the PR reaches
equilibrium.

## Concrete steps

Working directory: repository root.

```plaintext
Focused Rust:
      PYO3_USE_ABI3_FORWARD_COMPATIBILITY=0 cargo test \
        --manifest-path rust_extension/Cargo.toml --no-default-features \
        --features python --lib traceback_capture -- --test-threads=1
Gates: make check-fmt; make test; make lint-rust
CodeScene: cs delta origin/main --output-format json
```

## Validation and acceptance

- The focused capture suite passes after each refactor.
- `cs delta origin/main --output-format json` reports no findings.
- `cs check` reports at least 9.00 for `walker.rs` and `frames.rs`.
- `make test` and `make lint-rust` pass.
- Post-merge `Coverage (main)` publishes the `codescene-report` artefact and
  uploads it from the 3.14 lane, and every required lane advances its baseline.

## Idempotence and recovery

Every step is re-runnable. Test fixtures live in `tmp_path` and disappear with
their tests. Refactors are committed one method at a time so a failed milestone
can be reverted without losing earlier work.

## Artefacts and notes

Baseline delta summary (reconnaissance):

```plaintext
walker.rs 8.36: retain_group complex(13)/bumpy(3); module mean complexity 5.00;
                mean args 4.57; capture_exception_payload(5), visit(5), retain_link(6)
frames.rs 8.81: collect_traceback_frames complex(11), args(5); module mean 4.86
container.rs 9.14: render_entries large(73)/args(6); finish_body bumpy/args(7)
frame_build.rs 9.68: lookup_source_line args(6)
message.rs 9.22: group_members_text complex(13)/bumpy; render_args complex(10)
message/build.rs 9.09: build_message bumpy; joined_args bumpy; module mean 4.22
notes.rs 9.44: retain_notes complex(13)/bumpy/large(73)
payload.rs 9.38: duplication set_string_list_item/set_frame_list_item
frame_filter_truncation_tests.rs 9.55: large method(79)
plus duplication in five other test modules
```

## Interfaces and dependencies

- New internal value types only: a capture context for the frame collectors and
  a source-location value for `frame_build.rs`. Both stay `pub(super)`/private.
- No new dependencies.
- `tests/build_tools_support.fake_executable` is reused rather than duplicated.

## Revision note

- 2026-11-29: Initial plan written from the issue, the task's coding plan and
  local `cs` reconnaissance. No revisions yet.
- 2026-11-29: Recorded EP-M1–EP-M9 completion, the child-module decision, the
  module-wide duplication discovery and the clean local delta. Remaining work
  is the full gate run, the hosted CodeScene confirmation and delivery.
- 2026-11-29: Added the review rounds' corrections (tuple ceiling, group
  shortening, notes and group lower bounds) and the schema field the last one
  needed. Rounds four and five added the probe, failed-entry and failed-read
  marker fixes, and round six the audit-hook origin check. Remaining work is
  unchanged.
- 2026-11-29: Rebased onto `main` at `619b9e31` (Pack LICENSE into the source
  distribution). The replayed commits have new SHAs, which the progress entries
  above now name, and `tests/test_release_sdist_verification.py` gained main's
  `PKG-INFO` member and case. The comparison base for the delta and the
  assessments is now `619b9e31`.
- 2026-11-29: Marked the implementation complete after the nine-gate run on
  `e8c5a7e1`, and pointed the plan's current-workflow references at the split
  sdist module. Delivery (merge and the post-merge coverage check) remains in
  `EP-M10`.
- 2026-11-29: Responded to the ExecPlan assessment: raised the file and code
  tolerances with a recorded escalation (D14), restated the schema constraint
  as the non-breaking optional-field policy, corrected three marker
  documentation claims, and recorded the red-to-green evidence and the two
  remaining `make test` prerequisites.
- 2026-11-29: Second assessment round: corrected the net-line total to 1,402,
  narrowed the note-probe wording to a string probe, revised the
  characterization and seam evidence obligations with their rationale, and
  recorded `cargo fetch --locked` plus the exact pytest environment as the
  remaining `make test` recipe steps.
- 2026-11-29: Rebased onto `c27b6695` after main's #706 superseded the
  test-side publication fix; dropped the shim, its regression test and the
  split module, recorded the final twelve-step gate run on `4bd6afd8`, and
  escalated the missing `CS_ACCESS_TOKEN` as the remaining publication blocker
  for `EP-M10`.
- 2026-11-29: Addressed the hosted review's eight inline findings and its
  Developer Guide check, added the focused Python wording tests, and recorded
  the deliberate omission of an end-to-end audit-hook test (D16).
- 2026-11-29: Cleared a second local review round (four code findings and the
  marker documentation), fixed two module-length failures it exposed
  (`_adapter_record.py`, the group tests), and recorded the trybuild
  interference disposition (D18).
- 2026-11-29: Third local review round: updated the developer guide's group
  member description and marked a budget-refused live-stack frame as a lower
  bound, with the stack harness extended to exercise it.
- 2026-11-29: Rebased onto `e3756587` and reconciled the group marker with the
  new bounded formatter and its reference renderer (D20); the delta is clean
  and the lib suite passes 1364 tests.
- D15. Reserve the argument-rendering vectors only when `should_render` is set.
  The earlier code allocated two empty vectors for every descendant captured
  after the aggregate budget was spent; moving the reservations inside the
  branch keeps the same output and removes the wasted allocation. Date/Author:
  2026-11-29, agent.
- D16. Do not add an end-to-end audit-hook test. `sys.addaudithook` cannot be
  removed once installed, so a test that installs one would apply to every
  later test in the same interpreter and could fail them for unrelated reasons.
  The classifier is unit-tested for both origins (a Python-raised error and the
  interpreter's own error), and the collector branch that consumes it is
  unchanged from the base. The residual gap is recorded here rather than
  claimed as covered. Date/Author: 2026-11-29, agent.
- D17. Return group members as `Option<ExceptionPayload>`, not a boxed
  `MemberOutcome`. The caller handles both drop cases identically and the
  failure count is recorded inside `retain_member`, so the enum existed only to
  carry a heap allocation. The marker semantics are unchanged. Date/Author:
  2026-11-29, agent.
- D18. Treat the local trybuild failure observed during the final6 run as
  interference, not a regression. The scrutineer's step 7 overlapped the edits
  that became `41268a11` (its own report records the dirty tree), the four
  `unused_must_use_*` fixtures and their `#[must_use]` attributes are untouched
  by this branch, and the hosted 3.12-3.14 lanes on `51bb9c91` passed the same
  compile-time harness. A clean local rerun was started but exceeded the
  30-minute background limit under the shared compile pool; the hosted lane is
  the deciding evidence. Date/Author: 2026-11-29, agent.
- D19. Keep `exceptions_omitted` a measured count when a scan fails. Two review
  rounds gave opposite guidance — one asked for a positive placeholder so the
  text tail appears, the next called that an invented count. The marker
  contract is that counts are measured and flags qualify them: the failure is
  reported through `failed_elements` and `members_truncated`,
  `exceptions_omitted_is_lower_bound` says any count is a minimum, and the
  truncation summary reports the loss even when the structural tail is absent.
  Date/Author: 2026-11-29, agent.
- D20. Reconcile the group lower-bound wording with main's bounded formatter by
  carrying it into `exception/render.rs` and its reference renderer, extending
  the property strategy with the new field, and extracting a tail writer in
  each so the added qualifier does not create nested conditional blocks. The
  behaviour is unchanged from the reviewed head; only the host module moved.
  Date/Author: 2026-11-29, agent.
