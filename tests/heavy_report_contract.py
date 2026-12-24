"""Rules for how the heavy-tests workflow reports a failed scheduled run.

The shared action owns how an issue is found, opened and commented on, and is
tested where it lives. This workflow owns when the action runs, what its token
may do and what it is told, so those are what these rules judge.
"""

from __future__ import annotations

import typing as typ

from tests.heavy_workflow_document import (
    HEAVY_JOB,
    REPORT_JOB,
    WORKFLOW,
    Document,
    Job,
    Step,
    job,
    steps,
)

_ACTION: typ.Final[str] = (
    "leynos/shared-actions/.github/actions/report-scheduled-failure@"
)
#: The lane names the tracking issue, and the action reads failures from needs.
_INPUTS: typ.Final[dict[str, str]] = {
    "lane": "heavy-tests",
    "needs": "${{ toJSON(needs) }}",
}
_CONDITIONS: typ.Final[frozenset[str]] = frozenset({
    "always()",
    "github.event_name == 'schedule'",
    "contains(needs.*.result, 'failure')",
})


def report_problems(document: Document) -> list[str]:
    """Return the complaints about the scheduled-failure reporting job.

    Parameters
    ----------
    document : Document
        The parsed workflow.

    Returns
    -------
    list[str]
        One complaint per fault in the dependency, condition, token or step.
    """
    if REPORT_JOB not in document["jobs"]:
        return [f"the workflow must define a {REPORT_JOB!r} job"]
    found = job(document, REPORT_JOB)
    return [*_job_problems(found), *_step_problems(found)]


def _job_problems(found: Job) -> list[str]:
    """Return the complaints about when the job runs and what it may write."""
    checks = {
        "the reporting job must depend on the heavy job": (
            found.get("needs") in (HEAVY_JOB, [HEAVY_JOB])
        ),
        "the reporting job must run only when a scheduled run's job failed": (
            _condition_terms(str(found.get("if", ""))) == _CONDITIONS
        ),
        "the reporting job must hold issues: write and nothing else": (
            found.get("permissions") == {"issues": "write"}
        ),
    }
    return _failed(checks)


def _step_problems(found: Job) -> list[str]:
    """Return the complaints about the reporting job's only step."""
    found_steps = steps(found, subject=f"{WORKFLOW} job {REPORT_JOB!r}")
    if len(found_steps) != 1:
        return ["the reporting job must have exactly one step"]
    step: Step = found_steps[0]
    checks = {
        "the reporting step must use the shared reporting action": (
            str(step.get("uses", "")).startswith(_ACTION)
        ),
        "the reporting step must run unconditionally": "if" not in step,
        f"the reporting step must pass exactly {_INPUTS!r}": (
            step.get("with") == _INPUTS
        ),
    }
    return _failed(checks)


def _failed(checks: dict[str, bool]) -> list[str]:
    """Return the complaint for each check that does not hold."""
    return [complaint for complaint, holds in checks.items() if not holds]


def _condition_terms(condition: str) -> frozenset[str]:
    """Return the conjuncts of an ``if`` expression with whitespace collapsed.

    Each term is compared whole, so an ``||``, an inverted comparison or an
    added ``&& false`` gives a set that differs from the required one.

    Returns
    -------
    frozenset[str]
        The terms joined by ``&&``, without the ``${{ }}`` wrapper.
    """
    text = " ".join(condition.split()).removeprefix("${{").removesuffix("}}")
    return frozenset(term.strip() for term in text.split("&&"))
