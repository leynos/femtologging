"""Contract tests for how CI workflows provision the Makefile parser.

Makeutil parses the Makefile into structured rules and variables, so the
contract suite can assert interfaces without depending on whitespace or nearby
source text; every full-suite job must install it.
"""

from __future__ import annotations

import re
import typing as typ

import pytest

from tests import makeutil_contract
from tests.make_contract_helpers import (
    mapping,
    objects,
    sole_workflow_step,
    workflow_job,
)

# Every full-suite job must install the prebuilt Makefile parser itself.
_MAKEUTIL_WORKFLOW_JOBS: typ.Final = (
    (".github/workflows/ci.yml", "build-test"),
    (".github/workflows/heavy-tests.yml", "heavy"),
    # The trunk's coverage lanes run the same contract suite, which parses the
    # Makefile before asserting anything about it.
    (".github/workflows/coverage-main.yml", "coverage-measure"),
)


def test_ci_installs_makeutil_for_each_full_suite() -> None:
    """CI must provide the Makefile parser to every full-suite job."""
    for workflow_path, job_name in _MAKEUTIL_WORKFLOW_JOBS:
        job = workflow_job(workflow_path, job_name)
        environment = mapping(
            job.get("env", {}), subject=f"{workflow_path} {job_name} environment"
        )
        for key in ("MAKEUTIL_REVISION", "MAKEUTIL_TOOLCHAIN"):
            assert key not in environment, (
                f"{workflow_path} {job_name} must not carry the from-source {key}"
            )
        contract = f"{workflow_path} {job_name} Makeutil"
        install_step = sole_workflow_step(workflow_path, job_name, "Install makeutil")
        makeutil_contract.assert_installation(install_step, contract=contract)
        makeutil_contract.assert_verification(
            install_step,
            sole_workflow_step(workflow_path, job_name, "Verify makeutil"),
            contract=contract,
        )
        makeutil_contract.assert_verification_follows_install(
            objects(job.get("steps"), subject=f"{contract} steps"),
            contract=contract,
        )


#: A revision, not a branch, tag or abbreviated digest: 40 lowercase hex digits.
_FULL_SHA: typ.Final = re.compile(r"@[0-9a-f]{40}$")

_SYNTHETIC_CONTRACT: typ.Final = "synthetic Makeutil"

_VERSION_CHECK_LINE: typ.Final = (
    'test "$(makeutil --version)" = "makeutil ${INSTALLED_VERSION}"'
)

_VALID_SCRIPT: typ.Final = """\
set -euo pipefail
test "$(makeutil --version)" = "makeutil ${INSTALLED_VERSION}"
makeutil parse Makefile | python3 -c \\
  'import json, sys; assert json.load(sys.stdin)["parse"]["status"] == "complete"'
"""

#: The same commands in a different order: every substring check still passes.
_REORDERED_SCRIPT: typ.Final = """\
set -euo pipefail
makeutil parse Makefile | python3 -c \\
  'import json, sys; assert json.load(sys.stdin)["parse"]["status"] == "complete"'
test "$(makeutil --version)" = "makeutil ${INSTALLED_VERSION}"
"""

_VALID_INSTALL: typ.Final[dict[str, object]] = {
    "name": "Install makeutil",
    "id": "makeutil",
    "uses": makeutil_contract.INSTALL_ACTION,
}

_VALID_VERIFY: typ.Final[dict[str, object]] = {
    "name": "Verify makeutil",
    "shell": "bash",
    "env": {"INSTALLED_VERSION": "${{ steps.makeutil.outputs.version }}"},
    "run": _VALID_SCRIPT,
}


def _install(**overrides: object) -> dict[str, object]:
    """Return the valid install step with `overrides` applied."""
    return {**_VALID_INSTALL, **overrides}


def _install_without(*keys: str) -> dict[str, object]:
    """Return the valid install step without `keys`."""
    return {key: value for key, value in _VALID_INSTALL.items() if key not in keys}


def _verify(**overrides: object) -> dict[str, object]:
    """Return the valid verify step with `overrides` applied."""
    return {**_VALID_VERIFY, **overrides}


def _verify_without(*keys: str) -> dict[str, object]:
    """Return the valid verify step without `keys`."""
    return {key: value for key, value in _VALID_VERIFY.items() if key not in keys}


def test_the_makeutil_action_is_pinned_to_a_full_commit_sha() -> None:
    """The action reference is an immutable full lowercase commit SHA."""
    assert _FULL_SHA.search(makeutil_contract.INSTALL_ACTION) is not None, (
        "install-makeutil must be pinned to a full 40-character lowercase commit SHA"
    )


def test_a_valid_makeutil_pair_satisfies_every_helper() -> None:
    """A correctly pinned install and verify pair passes every helper."""
    makeutil_contract.assert_installation(_VALID_INSTALL, contract=_SYNTHETIC_CONTRACT)
    makeutil_contract.assert_verification(
        _VALID_INSTALL, _VALID_VERIFY, contract=_SYNTHETIC_CONTRACT
    )
    makeutil_contract.assert_verification_follows_install(
        [_VALID_INSTALL, _VALID_VERIFY], contract=_SYNTHETIC_CONTRACT
    )


@pytest.mark.parametrize(
    ("step", "refusal"),
    [
        (
            _install(
                uses="leynos/shared-actions/.github/actions/install-makeutil@main"
            ),
            "must use the pinned install-makeutil action",
        ),
        (
            _install(uses="leynos/shared-actions/.github/actions/install-makeutil@v1"),
            "must use the pinned install-makeutil action",
        ),
        (
            _install(
                uses="leynos/shared-actions/.github/actions/install-makeutil@8e6a325"
            ),
            "must use the pinned install-makeutil action",
        ),
        (
            _install(
                uses=(
                    "leynos/shared-actions/.github/actions/install-makeutil"
                    "@ebe2f3105334283441f4c915eb979a0f4b9f2c04"
                )
            ),
            "must use the pinned install-makeutil action",
        ),
        (
            _install(
                uses=(
                    "leynos/shared-actions/.github/actions/"
                    "install-makeutil-from-source"
                    "@8e6a325765ba382691d1b1c65fcccf1fc1d1b00c"
                )
            ),
            "must use the pinned install-makeutil action",
        ),
        (
            _install_without("uses"),
            "must use the pinned install-makeutil action",
        ),
        (
            _install(run="cargo install makeutil"),
            "must not also run an install command",
        ),
        (
            _install(**{"with": {}}),
            "must take the action's default version",
        ),
        (
            _install(**{"with": {"version": "0.1.2"}}),
            "must take the action's default version",
        ),
        (
            _install(**{"with": {"expected-sha256-override": "0" * 64}}),
            "must take the action's default version",
        ),
    ],
    ids=[
        "mutable-branch",
        "mutable-tag",
        "short-commit",
        "stale-commit",
        "source-install-action",
        "missing-reference",
        "source-install-command",
        "empty-inputs",
        "version-override",
        "digest-override",
    ],
)
def test_an_installation_mutation_is_refused(
    step: dict[str, object], refusal: str
) -> None:
    """Every weakened installation is refused with its own message."""
    with pytest.raises(AssertionError, match=refusal):
        makeutil_contract.assert_installation(step, contract=_SYNTHETIC_CONTRACT)


@pytest.mark.parametrize(
    ("install_step", "verify_step", "refusal"),
    [
        (_install_without("id"), _VALID_VERIFY, "install step needs id"),
        (_install(id="install-makeutil"), _VALID_VERIFY, "install step needs id"),
        (
            _install(**{"if": "always()"}),
            _VALID_VERIFY,
            "install step must run unconditionally and fail the job",
        ),
        (
            _install(**{"continue-on-error": True}),
            _VALID_VERIFY,
            "install step must run unconditionally and fail the job",
        ),
        (
            _VALID_INSTALL,
            _verify(**{"if": "always()"}),
            "verify step must run unconditionally and fail the job",
        ),
        (
            _VALID_INSTALL,
            _verify(**{"continue-on-error": True}),
            "verify step must run unconditionally and fail the job",
        ),
        (_VALID_INSTALL, _verify_without("env"), "verify step needs an env"),
        (
            _VALID_INSTALL,
            _verify(env="INSTALLED_VERSION=0.1.2"),
            "verify step needs an env",
        ),
        (
            _VALID_INSTALL,
            _verify(env={"OTHER": "${{ steps.makeutil.outputs.version }}"}),
            "must read the version the install action reports",
        ),
        (
            _VALID_INSTALL,
            _verify(env={"INSTALLED_VERSION": "${{ steps.other.outputs.version }}"}),
            "must read the version the install action reports",
        ),
        (
            _VALID_INSTALL,
            _verify(env={"INSTALLED_VERSION": "0.1.2"}),
            "must read the version the install action reports",
        ),
        (_VALID_INSTALL, _verify_without("run"), "must run a verification script"),
        (
            _VALID_INSTALL,
            _verify(run=["makeutil", "--version"]),
            "must run a verification script",
        ),
        (
            _VALID_INSTALL,
            _verify(run=_VALID_SCRIPT.replace(_VERSION_CHECK_LINE, "true")),
            "must compare the binary's version with the installed one",
        ),
        (
            _VALID_INSTALL,
            _verify(
                run=_VALID_SCRIPT.replace(
                    "makeutil parse Makefile", "makeutil parse Otherfile"
                )
            ),
            "must parse the repository Makefile",
        ),
        (
            _VALID_INSTALL,
            _verify(run=_VALID_SCRIPT.replace('== "complete"', '== "recovered"')),
            "must require a complete parse",
        ),
        (
            _VALID_INSTALL,
            _verify(
                run=_VALID_SCRIPT.replace(
                    _VERSION_CHECK_LINE, f"# {_VERSION_CHECK_LINE}"
                )
            ),
            "must run exactly the checks it names",
        ),
        (
            _VALID_INSTALL,
            _verify(run=_VALID_SCRIPT + "echo extra\n"),
            "must run exactly the checks it names",
        ),
        (
            _VALID_INSTALL,
            _verify(run=_REORDERED_SCRIPT),
            "must run exactly the checks it names",
        ),
        (
            _VALID_INSTALL,
            _verify(run=_VALID_SCRIPT + "# makeutil 0.1.2\n"),
            "must compare versions, never name one",
        ),
    ],
    ids=[
        "install-id-missing",
        "install-id-wrong",
        "install-condition",
        "install-soft-failure",
        "verify-condition",
        "verify-soft-failure",
        "verify-env-missing",
        "verify-env-not-a-mapping",
        "verify-output-missing",
        "verify-output-other-step",
        "verify-output-literal",
        "verify-script-missing",
        "verify-script-not-text",
        "verify-version-check-missing",
        "verify-parse-check-missing",
        "verify-complete-check-missing",
        "verify-version-check-commented",
        "verify-extra-command",
        "verify-reordered-commands",
        "verify-named-version",
    ],
)
def test_a_verification_mutation_is_refused(
    install_step: dict[str, object],
    verify_step: dict[str, object],
    refusal: str,
) -> None:
    """Every weakened verification is refused with its own message."""
    with pytest.raises(AssertionError, match=refusal):
        makeutil_contract.assert_verification(
            install_step, verify_step, contract=_SYNTHETIC_CONTRACT
        )


@pytest.mark.parametrize(
    ("steps", "refusal"),
    [
        ([], "must have an install step"),
        ([_VALID_INSTALL], "must verify makeutil right after installing it"),
        (
            [_VALID_INSTALL, {"name": "Fetch dependencies"}, _VALID_VERIFY],
            "must verify makeutil right after installing it",
        ),
        (
            [_VALID_VERIFY, _VALID_INSTALL],
            "must verify makeutil right after installing it",
        ),
    ],
    ids=["no-install", "no-verify", "verify-not-adjacent", "install-last"],
)
def test_a_verification_ordering_mutation_is_refused(
    steps: list[dict[str, object]], refusal: str
) -> None:
    """The verify step must directly follow the install it checks."""
    with pytest.raises(AssertionError, match=refusal):
        makeutil_contract.assert_verification_follows_install(
            steps, contract=_SYNTHETIC_CONTRACT
        )
