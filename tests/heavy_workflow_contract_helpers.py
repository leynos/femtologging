"""Rules for the scheduled heavy-tests workflow contract.

The nightly lane must install its Python test tools from ``uv.lock`` rather
than resolving them at run time, and it must make a red run visible. Each rule
returns one complaint per violation, so the contract test can prove every
judgement against a deliberately broken copy as well as the real file. The
Loom gates' own rules live in :mod:`tests.heavy_loom_gate_contract`, and the
document accessors these rules build on live in
:mod:`tests.heavy_workflow_document`.
"""

from __future__ import annotations

from tests.heavy_compile_gate_contract import (
    compile_command_problems,
    compile_loom_flag_problems,
)
from tests.heavy_formatter_gate_contract import formatter_command_problems
from tests.heavy_loom_gate_contract import loom_gate_problems, step_presence_problems
from tests.heavy_step_scope_contract import shell_problems
from tests.heavy_workflow_document import (
    BUILD_STEP,
    HEAVY_JOB,
    LOOM_STEP,
    REPORT_JOB,
    SYNC_COMMAND,
    SYNC_STEP,
    TEST_UTIL_CONFIG,
    TEST_UTIL_FEATURES,
    WORKFLOW,
    Document,
    Job,
    Step,
    env,
    job,
    run_text,
    steps,
)

_REPORT_CONDITIONS: frozenset[str] = frozenset({
    "always()",
    "github.event_name == 'schedule'",
    "contains(needs.*.result, 'failure')",
})
_REPORT_ACTION: str = "leynos/shared-actions/.github/actions/report-scheduled-failure@"


def install_problems(found: Job) -> list[str]:
    """Return the complaints about how the heavy job installs Python tools.

    Parameters
    ----------
    found : Job
        The parsed heavy job.

    Returns
    -------
    list[str]
        One complaint per way the install is unpinned, misconfigured, or
        ordered after the build that needs it.
    """
    subject = f"{WORKFLOW} job {HEAVY_JOB!r}"
    found_steps = steps(found, subject=subject)
    problems: list[str] = [
        "the heavy job must not install Python tools with pip"
        for step in found_steps
        if "pip install" in run_text(step)
    ]
    sync_at = next(
        (at for at, step in enumerate(found_steps) if step.get("name") == SYNC_STEP),
        None,
    )
    if sync_at is None:
        return [*problems, f"the job must have a {SYNC_STEP!r} step"]
    problems.extend(_sync_problems(found, found_steps[sync_at]))
    build_at = next(
        (at for at, step in enumerate(found_steps) if step.get("name") == BUILD_STEP),
        None,
    )
    if build_at is None:
        return [*problems, f"the job must have a {BUILD_STEP!r} step"]
    if build_at < sync_at:
        problems.append("the locked sync must run before the editable build")
    if TEST_UTIL_FEATURES not in " ".join(run_text(found_steps[build_at]).split()):
        problems.append(f"the editable build must pass {TEST_UTIL_FEATURES}")
    return problems


def _sync_problems(found: Job, sync: Step) -> list[str]:
    """Return the complaints about the locked dependency sync.

    The configuration may sit on the sync step or on the job that runs it;
    both put ``UV_CONFIG_FILE`` in effect for the sync.

    Parameters
    ----------
    found : Job
        The parsed heavy job, which supplies any inherited environment.
    sync : Step
        The locked dependency sync step.

    Returns
    -------
    list[str]
        One complaint per requirement the sync fails to impose.
    """
    problems: list[str] = []
    if "if" in sync:
        problems.append("the sync step must run unconditionally")
    if tuple(run_text(sync).split()) != SYNC_COMMAND:
        problems.append(f"the sync must run exactly `{' '.join(SYNC_COMMAND)}`")
    environment = {**env(found), **env(sync)}
    if not str(environment.get("UV_CONFIG_FILE", "")).endswith(TEST_UTIL_CONFIG):
        problems.append(f"the sync must use {TEST_UTIL_CONFIG}")
    if "env.pythonLocation" not in str(environment.get("UV_PYTHON", "")):
        problems.append("the sync must select the setup-python interpreter")
    return problems


def report_problems(document: Document) -> list[str]:
    """Return the complaints about the scheduled-failure reporting job.

    The shared action owns how an issue is found, opened and commented on, and
    is tested where it lives. This workflow owns when the action runs and what
    its token may do.

    Parameters
    ----------
    document : Document
        The parsed workflow.

    Returns
    -------
    list[str]
        One complaint per fault in the dependency, condition, token or step.
    """
    jobs = document.get("jobs")
    if not isinstance(jobs, dict) or REPORT_JOB not in jobs:
        return [f"the workflow must define a {REPORT_JOB!r} job"]
    found = job(document, REPORT_JOB)
    problems: list[str] = []
    needs = found.get("needs")
    if HEAVY_JOB not in ({needs} if isinstance(needs, str) else set(needs or ())):
        problems.append("the reporting job must depend on the heavy job")
    if _condition_terms(str(found.get("if", ""))) != _REPORT_CONDITIONS:
        problems.append(
            "the reporting job must run only when a scheduled run's job failed"
        )
    if found.get("permissions") != {"issues": "write"}:
        problems.append("the reporting job must hold issues: write and nothing else")
    problems.extend(_report_step_problems(found))
    return problems


def _condition_terms(condition: str) -> frozenset[str]:
    """Return the conjuncts of an ``if`` expression with whitespace collapsed.

    Each term is compared whole, so an ``||``, an inverted comparison or an
    added ``&& false`` gives a set that differs from the required one.

    Returns
    -------
    frozenset[str]
        The terms joined by ``&&``, without the ``${{ }}`` wrapper.
    """
    text = " ".join(condition.split())
    if text.startswith("${{") and text.endswith("}}"):
        text = text[3:-2]
    return frozenset(term.strip() for term in text.split("&&"))


def _report_step_problems(found: Job) -> list[str]:
    """Return the complaints about the reporting job's only step."""
    found_steps = steps(found, subject=f"{WORKFLOW} job {REPORT_JOB!r}")
    if len(found_steps) != 1:
        return ["the reporting job must have exactly one step"]
    step = found_steps[0]
    problems: list[str] = []
    if not str(step.get("uses", "")).startswith(_REPORT_ACTION):
        problems.append("the reporting step must use the shared reporting action")
    if "if" in step:
        problems.append("the reporting step must run unconditionally")
    return problems


def loom_position_problems(found: Job) -> list[str]:
    """Return the complaint when the Loom step is not the heavy job's last.

    Parameters
    ----------
    found : Job
        The parsed heavy job.

    Returns
    -------
    list[str]
        A complaint when the Loom step is missing or not last, else ``[]``.
    """
    names = [step.get("name") for step in steps(found, subject=HEAVY_JOB)]
    if not names or names[-1] != LOOM_STEP:
        return [f"the {LOOM_STEP!r} step must remain last, found {names!r}"]
    return []


def workflow_problems(document: Document) -> list[str]:
    """Return every complaint about the workflow.

    Parameters
    ----------
    document : Document
        The parsed workflow.

    Returns
    -------
    list[str]
        The combined install, reporting and ordering complaints.
    """
    heavy = job(document, HEAVY_JOB)
    return [
        *install_problems(heavy),
        *report_problems(document),
        *step_presence_problems(heavy),
        *compile_command_problems(heavy),
        *compile_loom_flag_problems(document, heavy),
        *formatter_command_problems(document, heavy),
        *loom_gate_problems(heavy),
        *shell_problems(document, heavy),
        *loom_position_problems(heavy),
    ]
