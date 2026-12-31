"""Hold the trunk cache warm-up to the pull-request lane it warms.

``cache-warm.yml`` is worth running only while its compiler-cache keys match
those ``ci.yml`` reads. An sccache key covers the compiler, its flags and the
environment, so a difference in either workflow silently turns every hit into a
miss while both stay green. These tests compare the two parsed workflows with
each other; they fix no command, pin or value of their own.
"""

from __future__ import annotations

import typing as typ
from pathlib import Path

from tests.workflow_document_helpers import job_steps, load_workflow, step_using

WORKFLOWS: typ.Final = Path(__file__).resolve().parents[1] / ".github" / "workflows"

#: Inputs of the coverage action that choose what is measured or published
#: after the build, and so cannot change what the build-only run compiles.
AFTER_BUILD: typ.Final = ("pytest-workers", "with-ratchet", "publish-artefact")


def _job(workflow: str, job: str) -> tuple[dict[str, typ.Any], list[typ.Any]]:
    """Return a job's mapping and its steps."""
    document = load_workflow(WORKFLOWS / workflow)
    return document["jobs"][job], job_steps(document, job)


def _step(workflow: str, job: str, action: str) -> dict[str, typ.Any]:
    """Return the job's step that uses `action`."""
    return step_using(_job(workflow, job)[1], action)


def test_the_warm_up_compiles_under_the_pull_request_environment() -> None:
    """The two jobs export the same environment to every compile."""
    warm, _ = _job("cache-warm.yml", "warm")
    pull_request, _ = _job("ci.yml", "build-test")
    expected = dict(pull_request["env"], UV_PYTHON="3.12")
    assert warm["env"] == expected, "cache-warm.yml's job env differs from ci.yml's"


def test_the_warm_up_sets_up_rust_as_the_pull_request_does() -> None:
    """The toolchain action and its flags match."""
    warm = _step("cache-warm.yml", "warm", "setup-rust")
    pull_request = _step("ci.yml", "build-test", "setup-rust")
    assert (warm["uses"], warm["with"]) == (
        pull_request["uses"],
        pull_request["with"],
    ), "cache-warm.yml sets up Rust differently from ci.yml"


def test_the_warm_up_builds_the_instrumented_tests_the_pull_request_runs() -> None:
    """The coverage selection and environment match, and nothing is run."""
    warm = _step("cache-warm.yml", "warm", "generate-coverage")
    pull_request = _step("ci.yml", "build-test", "generate-coverage")
    selection = {
        name: value
        for name, value in pull_request["with"].items()
        if name not in AFTER_BUILD
    }
    assert warm["uses"] == pull_request["uses"], "the coverage action pins differ"
    assert warm["env"] == pull_request["env"], "the coverage environments differ"
    assert warm["with"] == dict(selection, **{"build-only": "true"}), (
        "the warm-up must build the pull request's selection and run nothing"
    )
