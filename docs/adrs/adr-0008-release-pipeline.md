# Architectural decision record (ADR) 0008: attested, reconciled release pipeline

## Status

Accepted — 2026-10-26: build one sdist and every supported native wheel, attest
them, and reconcile each filename across PyPI and GitHub Releases before
publishing.

## Date

2026-10-26.

## Context and problem statement

`femtologging` is a mixed Python and Rust package built with maturin. It needs
a release process that publishes one source distribution and every supported
native wheel to PyPI, attests the built files, and mirrors those same bytes to
a GitHub Release. The first release has not yet been published, so the workflow
and package configuration must be in place before creating its first tag.

The existing build configuration enabled `test-util` persistently so coverage
could exercise timed-rotation hooks. That configuration also applies to
ordinary maturin builds, which would put test-only APIs in production wheels.
The project therefore needs a production feature set alongside scoped coverage,
development and heavy-test overrides.

Reruns also need explicit handling. Native wheels rebuilt under the same
versioned filenames are rarely byte-identical, PyPI rejects a second upload of
an existing filename, and a GitHub Release asset must not be replaced after a
consumer may have downloaded it. A partial release must resume safely without
changing bytes already published at either destination.

## Decision drivers

- Build a native wheel matrix and exactly one sdist on every release build.
- Fail pull-request CI when the sdist is missing or duplicated.
- Keep test-only hooks out of production packages while retaining them for
  coverage and development tests.
- Attest the wheel and sdist files and publish through PyPI Trusted Publishing.
- Make a rerun of the same tag idempotent without overwriting existing files.
- Publish the GitHub Release only after its distribution assets match PyPI.
- Give each workflow job only the permissions it needs.

## Options considered

1. **Publish only from a local build.** This avoids workflow complexity, but
   leaves the build, attestation and release process dependent on a
   maintainer's machine and does not verify the sdist in pull-request CI.
2. **Upload every rebuilt file and replace GitHub assets on reruns.** This is
   simple, but the replacement can change bytes under a published filename and
   invalidate consumers' earlier digest or attestation checks.
3. **Build, attest and reconcile each filename across both destinations**
   (chosen). Existing bytes have a fixed precedence, destinations receive only
   names they lack, and publication stops if existing destinations disagree.

## Decision outcome

Adopt the workflow in `.github/workflows/release.yml` and its reusable
`.github/workflows/build-wheels.yml` workflow. The release workflow triggers on
`v*.*.*` tag pushes, sets top-level `permissions: {}`, grants permissions per
job, disables cancellation for a queued rerun of the same tag, and sets
`persist-credentials: false` on every checkout.

The reusable build produces CPython 3.12, 3.13 and 3.14 wheels for Linux x86_64
and aarch64, macOS x86_64 and arm64, and Windows x86_64. Wheels are
per-interpreter rather than ABI3. The Linux x86_64 leg also builds exactly one
sdist through the maturin backend. Pull-request CI calls this workflow;
`verify-wheel-install` checks sdist cardinality, inspects the sdist contents,
installs a native wheel and installs a rebuilt sdist into fresh environments.
Each building job also probes the wheels it just produced, before it uploads
them: the Linux legs install and import every wheel inside a manylinux image
that carries the interpreters it built for, under QEMU emulation on aarch64,
and the macOS and Windows legs probe on the runner that built them. A failed
probe stops the upload, so a wheel that cannot install or import never reaches
an artefact. `scripts/probe_manylinux_wheels.sh` and
`scripts/probe_host_wheels.sh` hold that logic; both run
`scripts/release_wheel_probe.py` from an empty directory so the checkout cannot
satisfy the import they prove. Both isolated sdist builds constrain maturin to
the maturin pinned in `pyproject.toml`, keeping their backend aligned with the
wheel builder. Python 3.15, free-threaded and Windows arm64 wheels are not in
this matrix.

Linux builds and wheel verification run on `ubuntu-latest` on every trigger,
release tags included. Neither job is on the critical path and neither feeds a
cache the pull-request lanes restore (the sdist step's uv cache is a GitHub
cache on the hosted pool), so a larger metered runner buys nothing, and
untrusted pull-request code never executes on a self-hosted pool. The release
build therefore trusts GitHub's hosted runner service to produce the uploaded
files, as the macOS and Windows legs already do; the hosted attestation job
records the artefact digests but does not independently prove the build
runner's integrity. Pull-request CI exercises the reusable wheel jobs on the
same runner but not the tag-triggered publication, so the release path stays
unverified until a tag runs it (change of 12 December 2026, DF12-91).

The workflow phases are:

- `check-version` compares the tag with `rust_extension/Cargo.toml` and
  `pyproject.toml`, and reports whether the version is a pre-release. The Cargo
  crate remains `publish = false` and is shipped only within the wheel.
- `build` calls the reusable native wheel and sdist build.
- `attest` collects every wheel and exactly one sdist, generates build
  provenance for those files, and carries them with a run-unique Sigstore
  bundle in one `release-dist` artefact.
- `draft-release` creates or reuses the tag's draft GitHub Release and carries
  its current assets forward for reconciliation.
- `publish-pypi` runs in the `pypi` environment with only `contents: read` and
  `id-token: write`. It reads the PyPI Simple index, stages filenames PyPI does
  not already hold, then uses `pypa/gh-action-pypi-publish` with
  `skip-existing: true` under Trusted Publishing.
- `publish-release` uses PyPI's bytes for any name PyPI already holds, uploads
  only missing release assets, attaches only provenance bundles whose subjects
  match the published bytes, verifies matching SHA-256 digests and attestation
  coverage across both destinations, and then publishes the draft. It marks a
  release as a pre-release when `check-version` reports one.

### Reconciliation and reruns

For each distribution filename, existing PyPI bytes are canonical first,
existing GitHub Release bytes second, and the current build third. Only missing
names are staged for upload. The workflow uses no `--clobber` option. A rerun
of a complete release therefore uploads no new distribution files and succeeds
after verifying both destinations.

If PyPI and GitHub already hold different bytes under the same filename,
verification fails, and the release remains a draft. Recovery is manual. Remove
the inconsistent GitHub Release asset because PyPI does not allow published
files to be deleted. Then rerun the same tag.

Attestations are bound to the bytes the release publishes, not to the bytes a
rerun happens to build. `scripts/release_attestations.py` reads each bundle's
in-toto subjects, and `stage-github` attaches a bundle only when every subject
digest is a published digest. A bundle that attests a rebuilt file whose
canonical bytes came from PyPI is therefore skipped with a `::notice`. The
`verify` command then requires every published artefact to be covered by a
bundle that is actually attached: this run's staged bundle, or a bundle
downloaded from the release that an earlier run attached. A carried-over
artefact with no matching attestation fails verification and leaves the release
as a draft rather than attaching a bundle for other bytes.

The `verify` check is structural, not cryptographic. It reads each bundle's
in-toto subjects and compares their digests with the published bytes; it does
not validate the bundle's signature or signing certificate, and it does not run
`gh attestation verify`. An actor able to write release assets already controls
the bytes this check covers, so structural coverage is the intended guarantee.
Cryptographic provenance verification would be a change to the release contract
rather than a fix to this check.

### Production and test feature sets

The Cargo defaults remain unchanged:

```toml
default = ["extension-module", "python", "log-compat", "tracing-compat"]
```

`test-util` is a separate, non-default feature. The persistent
`features = ["python"]` setting in the `[tool.maturin]` table is the production
package configuration, so release wheels and the sdist exclude `test-util`. The
probe in `scripts/release_wheel_probe.py` checks that production wheels omit
the timed-rotation test hooks.

Coverage enables `test-util` through `.github/uv-test-util.toml`, selected with
an absolute `UV_CONFIG_FILE`. Development and heavy-test builds explicitly pass
`--features python,test-util`; `FEMTOLOGGING_EXPECT_TEST_UTIL=1` makes the test
suite fail early when those hooks are missing. Fresh-failure hooks remain a
known ungated test-only surface.

### Manual publishing settings

Before the first tag, maintainers must create the GitHub `pypi` environment and
restrict it to `v*.*.*` tags. They must also register a PyPI Trusted Publisher
with project `femtologging`, owner `leynos`, repository `femtologging`, workflow
`release.yml` and environment `pypi`. The project and publisher are not
registered by this repository change; the first release cannot publish until
those external settings exist.

## Consequences

- Pull requests verify that the build includes exactly one sdist and that
  both a wheel and rebuilt sdist install without test-only timed-rotation hooks.
- PyPI receives the production distributions through OIDC Trusted Publishing,
  and the GitHub Release becomes public only after cross-destination digest
  verification.
- Per-tag runs queue instead of cancelling an upload already in progress.
- Release telemetry is omitted; this repository has no release telemetry sink.
  Retry, polling and unpublished-project steps emit bounded `::notice` progress
  lines, and failures use `::error`, so the workflow record carries operation,
  tag, attempt, HTTP status and elapsed time without a metrics backend.
- The first release requires manual GitHub and PyPI publisher setup.

## Known risks

- A rerun that carries over bytes from PyPI or GitHub needs an attestation
  already attached to the release for those bytes. When no earlier run attached
  one, verification fails and the release stays a draft until a maintainer
  supplies a matching attestation or republishes the bytes.
- Existing PyPI/GitHub disagreement requires manual cleanup. PyPI files cannot
  be removed, so an inconsistent GitHub Release asset must be deleted before a
  rerun can converge.
- The release-wheel probe covers timed-rotation hooks. Fresh-failure test
  hooks remain a known ungated residual surface.
- The GitHub-hosted Linux build runner is part of the release supply-chain
  trust boundary and an availability dependency. A compromised runner could
  alter an artefact before the hosted attestation job records its digest.
- The release workflow is a single point of failure for publication
  correctness; contract tests and scratch-directory reconciliation tests cover
  the checked-in workflow steps and helpers.

## Addendum: test-only seams (2026-11-22)

The fresh-failure test hooks are gated behind the non-default `test-util`
feature alongside the timed-rotation hooks, so the known ungated surface noted
in the accepted text above no longer applies. The Python package no longer
re-exports the four underscore-prefixed rotation wrappers, and a production
build does not define them or the runtime attachment snapshot in the private
`femtologging._rust_compat` module either. Test code imports them from that
module in a `test-util` build.

The address-returning `handler_ptrs_for_test()` and `filter_ptrs_for_test()`
Python methods are replaced by `handler_identities_for_test()` and
`filter_identities_for_test()`. These return opaque `AttachmentIdentity` tokens
backed by `Weak` references: the tokens compare by allocation identity, are not
registered with the Python module, and expose no native address.

`make check-api-boundary` enforces the boundary. It builds a release wheel from
the production maturin configuration, runs `scripts/release_wheel_probe.py`
against the native module, the `FemtoLogger` type, the package namespace and
the shipped stub, and compiles standalone default-feature Rust probes that must
fail to resolve `TestConfig` and `with_writer_for_test()`. The probes stay
outside trybuild because the crate's own dev-dependency enables `test-util` for
every `cargo test` build, so a generated trybuild crate would inherit it.

## Addendum: source distribution licence and provenance (2026-11-29)

The source distribution must include the repository's `LICENSE`. Maturin
declares the file in `PKG-INFO` but needs an explicit sdist include entry in
`pyproject.toml` to pack it. The wheel build workflow requires `PKG-INFO` and
checks each `License-File` header against the members of the archive. Pull
request CI runs the same check as the release workflow.

The attest phase now creates separate provenance bundles for the wheels and the
source distribution. When a rerun publishes a missing source distribution, the
GitHub Release can use its new bundle alongside the provenance of wheels
already on PyPI. Every carried-over wheel still needs an attestation that
matches its published bytes.
