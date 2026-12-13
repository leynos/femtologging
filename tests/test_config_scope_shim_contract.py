"""Keep every required context reporting when a pull request is config-only.

A job-level ``if:`` that skips a matrix job reports its unexpanded name, so
the expanded ``build-test (3.12)`` context that the ruleset requires would
never arrive on a config-only pull request. ``ci.yml`` therefore pairs the
``build-test`` matrix with a shim that runs only in the opposite case and
publishes the same names. These contracts hold that pairing, the one condition
the lane may carry, and that the config-only list never takes in Markdown the
lane lints.
"""

from __future__ import annotations

import re
import typing as typ

import pytest
import yaml

from tests.ci_config_scope_contract import (
    CLASSIFIER_CONDITION,
    job_condition_is_acceptable,
    matrix_cells,
)
from tests.make_contract_helpers import mapping, objects, repo_root, workflow_job

CI_WORKFLOW: typ.Final = ".github/workflows/ci.yml"
LANE: typ.Final = "build-test"
SHIM: typ.Final = "build-test-config-only"
SHIM_CONDITION: typ.Final = (
    "!cancelled() && needs.changes.outputs.config-only == 'true'"
)
_REFERENCE: typ.Final = re.compile(r"\$\{\{\s*matrix\.([A-Za-z0-9_-]+)\s*\}\}")


def _names(job: dict[str, object]) -> list[str]:
    """Render a matrix job's check name for each executed cell.

    Parameters
    ----------
    job : dict[str, object]
        A job with a ``name`` template.

    Returns
    -------
    list[str]
        The sorted check names, one per cell.
    """
    cells = matrix_cells(job)
    assert cells is not None, "the matrix must be statically expandable"
    template = str(job["name"])
    names = [
        _REFERENCE.sub(lambda match, cell=cell: str(cell[match.group(1)]), template)
        for cell in cells
    ]
    assert not any("${{" in name for name in names), names
    return sorted(names)


def test_the_shim_publishes_exactly_the_lane_names() -> None:
    """Expand both matrices: one job publishes each context whichever way it falls."""
    lane = workflow_job(CI_WORKFLOW, LANE)
    shim = workflow_job(CI_WORKFLOW, SHIM)
    assert _names(shim) == _names(lane), "shim and lane must publish the same names"
    assert "build-test (3.12)" in _names(shim), "the required context must be published"


def test_the_lane_and_the_shim_split_on_the_classifier() -> None:
    """The lane runs on the classifier's condition, the shim on its opposite."""
    lane = workflow_job(CI_WORKFLOW, LANE)
    shim = workflow_job(CI_WORKFLOW, SHIM)
    assert lane.get("needs") == "changes", "the lane must need changes"
    assert shim.get("needs") == "changes", "the shim must need changes"
    assert job_condition_is_acceptable(lane), (
        "the lane condition is not the classifier's"
    )
    assert "if" in lane, "the lane must be gated by the classifier"
    body = str(shim["if"]).removeprefix("${{").removesuffix("}}")
    assert " ".join(body.split()) == SHIM_CONDITION, "the shim runs on the other side"


@pytest.mark.parametrize(
    "condition",
    [
        "!cancelled() && needs.changes.outputs.config-only != 'false'",
        "needs.changes.outputs.config-only != 'true'",
        f"{CLASSIFIER_CONDITION} && github.actor != 'x'",
        "false",
    ],
)
def test_a_near_miss_condition_is_refused(condition: str) -> None:
    """Only the classifier's exact condition may stand on a gate.

    Parameters
    ----------
    condition : str
        A condition that is not the classifier's.
    """
    assert not job_condition_is_acceptable({"if": condition}), condition
    wrapped: dict[str, object] = {"if": f"${{{{ {CLASSIFIER_CONDITION} }}}}"}
    assert job_condition_is_acceptable(wrapped), "the classifier condition is refused"
    assert job_condition_is_acceptable({}), "an unconditional gate is refused"


def test_the_wheels_wait_for_the_classifier() -> None:
    """The wheel build is paid compute that a config-only pull request skips."""
    wheels = workflow_job(CI_WORKFLOW, "build-wheels")
    assert wheels.get("needs") == "changes", "the wheels must need changes"
    assert job_condition_is_acceptable(wheels), (
        "the wheels condition is not the classifier's"
    )
    assert "if" in wheels, "the wheels must be gated by the classifier"


def test_the_config_only_list_holds_no_markdown() -> None:
    """Keep Markdown out of the config-only list.

    ``make markdownlint`` runs inside the skipped lane, so a pull request
    changing a Markdown file, an issue or pull request template included, has
    to run it. The classifier's default list holds the templates, so the
    workflow passes an explicit list without them.
    """
    document = mapping(
        yaml.safe_load((repo_root() / CI_WORKFLOW).read_text(encoding="utf-8")),
        subject=CI_WORKFLOW,
    )
    changes = mapping(
        mapping(document["jobs"], subject="jobs")["changes"], subject="changes"
    )
    classify = next(
        step
        for step in objects(changes["steps"], subject="steps")
        if step.get("id") == "classify"
    )
    listed = str(mapping(classify["with"], subject="with")["config-only-paths"])
    markdown = [
        line
        for line in listed.split()
        if line.endswith((".md", "/**")) or "TEMPLATE" in line
    ]
    assert listed.strip(), "ci.yml must pass an explicit config-only-paths list"
    assert not markdown, markdown


def test_the_classifier_honours_the_ubicloud_switch() -> None:
    """Keep the classifier runnable when the Ubicloud switch is off.

    ``build-test`` and the wheel build wait for ``changes``, so a ``changes``
    job pinned to an Ubicloud runner would hold them while the switch has
    retired that pool.
    """
    changes = workflow_job(CI_WORKFLOW, "changes")
    runner = " ".join(str(changes["runs-on"]).split())
    assert "vars.UBICLOUD_RUNNERS == 'off'" in runner, (
        "the classifier job must fall back to a hosted runner when the switch is off"
    )
