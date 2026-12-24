"""Deliberate breaks of how the heavy-tests workflow reports a failure.

Each function mutates a deep copy of the parsed workflow in one way that
:mod:`tests.heavy_report_contract` must report.
"""

from __future__ import annotations

import typing as typ

import pytest

from tests.heavy_workflow_document import REPORT_JOB, job, raw_steps, steps

if typ.TYPE_CHECKING:
    from tests.heavy_workflow_document import Document


def _report_without_needs(document: Document) -> None:
    """Remove the reporting job's dependency on the heavy job."""
    job(document, REPORT_JOB).pop("needs", None)


def _report_always(document: Document) -> None:
    """Run the reporting job on every outcome."""
    job(document, REPORT_JOB)["if"] = "always()"


def _report_manual_runs(document: Document) -> None:
    """Report every event except a scheduled one."""
    found = job(document, REPORT_JOB)
    found["if"] = str(found["if"]).replace("==", "!=")


def _report_disabled_condition(document: Document) -> None:
    """Keep the required terms but add a conjunct that disables the job."""
    found = job(document, REPORT_JOB)
    found["if"] = str(found["if"]).replace("}}", "&& false }}")


def _report_step_disabled(document: Document) -> None:
    """Keep the reporting step but stop it from running."""
    steps(job(document, REPORT_JOB), subject=REPORT_JOB)[0]["if"] = "false"


def _report_without_issue_write(document: Document) -> None:
    """Withhold the scope needed to raise an issue."""
    job(document, REPORT_JOB)["permissions"] = {"issues": "read"}


def _report_with_wider_token(document: Document) -> None:
    """Give the reporting job a scope it does not need."""
    job(document, REPORT_JOB)["permissions"]["contents"] = "write"


def _report_with_another_action(document: Document) -> None:
    """Replace the shared action with a different one."""
    steps(job(document, REPORT_JOB), subject=REPORT_JOB)[0]["uses"] = "a/b@c"


def _report_with_extra_step(document: Document) -> None:
    """Run a command in the job that holds the write token."""
    raw_steps(job(document, REPORT_JOB), subject=REPORT_JOB).append({"run": "true"})


def _report_to_another_lane(document: Document) -> None:
    """Send failures to a different tracking issue."""
    found = steps(job(document, REPORT_JOB), subject=REPORT_JOB)[0]
    found["with"]["lane"] = "another-lane"


def _report_without_results(document: Document) -> None:
    """Hide the failed jobs from the action, which then refuses to report."""
    steps(job(document, REPORT_JOB), subject=REPORT_JOB)[0]["with"]["needs"] = "{}"


def _report_job_removed(document: Document) -> None:
    """Remove the reporting job altogether."""
    document["jobs"].pop(REPORT_JOB)


REPORT_MUTATIONS = (
    pytest.param(_report_without_needs, id="report-without-needs"),
    pytest.param(_report_always, id="report-always"),
    pytest.param(_report_manual_runs, id="report-manual-runs"),
    pytest.param(_report_disabled_condition, id="report-disabled-condition"),
    pytest.param(_report_step_disabled, id="report-step-disabled"),
    pytest.param(_report_without_issue_write, id="report-without-issue-write"),
    pytest.param(_report_with_wider_token, id="report-with-wider-token"),
    pytest.param(_report_with_another_action, id="report-with-another-action"),
    pytest.param(_report_with_extra_step, id="report-with-extra-step"),
    pytest.param(_report_to_another_lane, id="report-to-another-lane"),
    pytest.param(_report_without_results, id="report-without-results"),
    pytest.param(_report_job_removed, id="report-job-removed"),
)
