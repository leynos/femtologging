# Architectural decision record (ADR) 0009: main-branch coverage publication

## Status

Accepted — 2026-11-19: pull requests measure coverage against the stored
baseline, and only the default branch publishes the baseline and the CodeScene
report. Both runner-provider cache stores receive the baseline.

## Date

2026-11-19.

## Context and problem statement

CV-005 separates coverage measurement from coverage publication. Before it, a
pull-request lane both measured coverage and published its report, and the
ratchet had never been enabled on that lane. The CodeScene token is a
deployment secret: it lives in the protected `codescene` environment, whose
deployment policy admits `main` alone, so no pull-request-reachable job may
read it.

The ratchet baseline is stored in the Actions cache, and its key carries the
operating system and the measured interpreter's major.minor. Two runner
providers serve this repository: Ubicloud runs the same-repository `3.12` pull
request lane, and GitHub-hosted runners serve every other lane, forks,
Dependabot pull requests and the main-branch measurement (4 December 2026
placement: only `3.12` is on Ubicloud). Each provider reads its own cache
store. A baseline written on one store is invisible to a lane running on the
other, and a lane that restores nothing compares against zero and can never
fail.

CodeScene attributes a report to a branch and commit by reading the clone it
runs in. The upload therefore needs the measured revision, not whichever ref
the default checkout resolves to.

## Decision drivers

- A pull request must know whether it lowers coverage before it merges.
- Branch code must never be able to read the CodeScene token.
- The ratchet must be able to fail on every pool that runs pull-request lanes.
- A CodeScene outage must not stop the regression baseline advancing.
- A failed lane must not withdraw a successful sibling lane's publication.
- Publication must remain attributable to the commit that was measured.

## Options considered

1. **Publish from the pull-request lane.** This keeps one workflow, but it
   puts the token within reach of a branch's workflow change, lets unmerged
   code advance the trunk's baseline, and sends CodeScene a report for every
   pull-request revision.
2. **Measure only on the default branch.** This removes the token exposure
   entirely, but a pull request then merges without any coverage check of its
   own change.
3. **Publish the baseline from the GitHub-hosted measurement job.** This is
   the simplest publisher, but same-repository pull requests run on Ubicloud
   and read a different cache store, so their ratchet would restore nothing and
   could never fail.
4. **Measure on pull requests without publishing; publish from the default
   branch into both stores** (chosen). The pull-request lane keeps a ratchet
   check and publishes nothing, and `coverage-main.yml` owns both persistent
   outputs.

## Decision outcome

Adopt `.github/workflows/ci.yml` for measurement and
`.github/workflows/coverage-main.yml` for publication. Both call the pinned
`leynos/shared-actions` actions at commit `203eedc`.

The pull-request lane runs `generate-coverage` with `with-ratchet: 'true'`,
`publish-artefact: 'false'` and `cache-provider: external`, and its job
declares no environment. It neither uploads a report nor contacts CodeScene.

`coverage-main.yml` triggers on a push to `main` alone and has four jobs:

- `coverage-measure` measures once per required Python lane (3.12, 3.13 and
  3.14) on a GitHub-hosted runner. It passes `publish-baseline: never` so it
  neither restores nor saves a cache, and hands each lane's figures to its
  publisher through a `coverage-baseline-handover-<python>` artefact.
- `coverage-baseline` ratchets those figures and saves them to the cache store
  the Ubicloud `3.12` pull-request lane reads.
- `coverage-baseline-hosted` ratchets the same figures and saves them to
  GitHub's cache store, which is what a fork or Dependabot pull request
  restores.
- `coverage-upload` runs in the `codescene` environment with only
  `contents: read`, checks out `${{ github.sha }}`, fetches the 3.14 report and
  uploads it. It runs on `!cancelled()`, so a failed sibling lane still lets a
  successful lane's report reach CodeScene, and a missing token skips the
  upload without failing the job: an upload outage cannot hide a coverage
  regression.

The publishers keep `fail-fast: false`, so one lane's ratchet failure does not
withdraw another's publication. Each publisher runs under `!cancelled()` and
publishes a lane only when that lane's hand-over is present. A missing
hand-over while every lane succeeded stays a failure, because that is a lost
publication rather than a lane that measured nothing.

`tests/test_coverage_environment_contract.py`,
`tests/test_coverage_upload_guard_contract.py`,
`tests/test_coverage_publisher_contract.py` and
`tests/test_coverage_reach_contract.py` hold the split to the files.

## Consequences

- A pull request fails its own check when it lowers coverage, without ever
  being able to read the token or write the baseline.
- A CodeScene outage, or an absent token, does not stop the baseline from
  advancing.
- The same figure is ratcheted twice, once per cache store; the duplication is
  the cost of serving two disjoint runner providers.
- CodeScene receives one report per measured commit, attributed to that
  commit.

## Known risks

- **Fail-open on a cache miss.** `generate-coverage` writes `0` into a
  baseline file its restore did not supply
  ([leynos/shared-actions#699](https://github.com/leynos/shared-actions/issues/699)).
  A lost cache entry therefore starts the baseline at zero, and that lane's
  ratchet cannot fail while the run still looks green. The pinned action
  reports its restore outcome (`metric ratchet-cache.restore=<hit|miss|…>` and a
  `generate-coverage ratchet cache` job-summary heading), and `ci.yml`
  additionally warns when the restored interpreter baseline is absent or zero,
  but neither repairs the gate; the fix belongs in the action.
- **Dependabot merge without a push event.** A Dependabot pull request merged
  by `dependabot-automerge` with `GITHUB_TOKEN` fires no push event, so that
  merge publishes nothing until the next push to `main`.
- **Two stores must stay in step.** A store written by neither publisher
  leaves the pool that reads it fail-open, which is why the hosted publisher
  exists even though the main-branch workflow cannot itself reach the hosted
  arm.
- **The 3.14 lane is the only report source.** Only that lane keeps its
  report, because CodeScene analyses one report per commit; a failure confined
  to that lane costs the report but not the baseline.

## References

- `.github/workflows/ci.yml` — pull-request measurement and ratchet.
- `.github/workflows/coverage-main.yml` — measurement, both publishers and the
  CodeScene upload.
- [leynos/shared-actions#699](https://github.com/leynos/shared-actions/issues/699)
  — zero-baseline fail-open exposure in `generate-coverage`.
- `docs/developers-guide.md`, section "Coverage publication".

## Addendum: 3.15 measurement and per-publisher lanes (2026-12-04)

Python 3.15 is a general availability release, so its lane is an ordinary lane
and needs a published baseline like the others. This addendum amends the
"Decision outcome" jobs list above; the rest of the decision stands.

- `coverage-measure` now measures every Python lane of `ci.yml`: 3.12, 3.13,
  3.14 and 3.15.
- `coverage-baseline` (Ubicloud) publishes the 3.12 figures alone, because the
  3.12 pull-request lane is the only lane that runs on Ubicloud and reads that
  cache store.
- `coverage-baseline-hosted` publishes every lane, which is what the hosted
  3.13, 3.14 and 3.15 lanes and a fork or Dependabot 3.12 lane restore.

## Addendum: coverage floor (2026-12-27)

The shared `generate-coverage` action now applies an 85% floor to the ratchet.
This addendum amends what the pull-request comparison fails on; the rest of the
decision stands.

- With a baseline above 85%, a pull request fails only when coverage falls
  below 85%, and a drop of more than one point warns.
- With a baseline at or below 85%, coverage more than one point under the
  baseline fails the pull request.

## Addendum: compiler cache warm-up (2026-12-31)

Publishing from the default branch gave pull requests a coverage baseline but
no compiler cache: `ci.yml` runs only on pull requests, so the first run of
each one compiled from nothing (63-64 minutes against 22-26 for later runs).
This addendum adds a second main-branch cache writer; the decision above stands.

- `cache-warm.yml` compiles, on each push to `main` that can change a compiled
  object, what the required `3.12` lane compiles. It runs no tests and writes
  only the Ubicloud store.
- It is worth its cost while the first run of a pull request saves more than
  about 11 minutes on average. That figure and the expected saving are
  estimates to be checked against measured first runs; a lane that does not
  raise the cache hit rate is removed.
- Rejected: leaving pull requests to start cold; adding a `push` trigger to
  `ci.yml`, which would run tests on `main` and complicate every step's
  condition; and warming from a hosted runner, whose cache store the Ubicloud
  lane never reads.
