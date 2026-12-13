"""Rules for the config-only classifier's condition and the matrix it gates.

A pull-request gate carries no job-level condition, with one exception: the
config-only classifier's, which a shim job in ``ci.yml`` covers with the same
check names (see ``tests/test_config_scope_shim_contract.py``). These helpers
hold that exception to its exact text and expand the matrices the two jobs
share.
"""

from __future__ import annotations

import re
import typing as typ

from tests.ci_gate_scope_contract import _matrix_combinations

#: The only job-level condition a gate may carry: "not a config-only pull
#: request", with ``!cancelled()`` so that a failed classifier runs the lanes
#: instead of skipping a required check.
CLASSIFIER_CONDITION: typ.Final[str] = (
    "!cancelled() && needs.changes.outputs.config-only != 'true'"
)

_EXPRESSION: typ.Final[re.Pattern[str]] = re.compile(
    r"^\$\{\{(?P<body>.*)\}\}$", re.DOTALL
)


def matrix_cells(job: dict[str, object]) -> list[dict[str, object]] | None:
    """Return the matrix cells a job executes.

    Returns
    -------
    list[dict[str, object]] | None
        The executing cells, one empty cell for a job without a matrix, or
        ``None`` when the matrix cannot be evaluated statically.
    """
    if "strategy" not in job:
        return [{}]
    return _matrix_combinations(job)


def job_condition_is_acceptable(job: dict[str, object]) -> bool:
    """Report whether a job's condition leaves a gate able to run.

    A gate carries no condition, except the config-only classifier's own,
    compared as whitespace-normalised text. A near miss (another output, a
    missing ``!cancelled()``, an extra term) is refused.

    Returns
    -------
    bool
        True when the job has no ``if`` or exactly the classifier's.
    """
    if "if" not in job:
        return True
    condition = job["if"]
    if not isinstance(condition, str):
        return False
    wrapped = _EXPRESSION.match(condition.strip())
    body = wrapped.group("body") if wrapped else condition
    return " ".join(body.split()) == CLASSIFIER_CONDITION
