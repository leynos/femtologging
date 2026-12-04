"""The runner-placement judgement: which runner a `runs-on` expression selects.

A lane that names an Ubicloud runner selects it by an expression that falls
back to the hosted pool for a fork or a Dependabot pull request. This module
holds that judgement; `test_runner_placement_contract.py` drives it over
constructed expressions and then over the real workflows.
"""

from __future__ import annotations

import re
import typing as typ

HOSTED_LABEL: typ.Final = "ubuntu-latest"
FORK_CONDITION: typ.Final = "github.event.pull_request.head.repo.fork"
#: The pull request's author, not `github.actor`: the actor is whoever
#: triggered the run, so a person pushing to a Dependabot branch would flip
#: the runner.
DEPENDABOT_CONDITION: typ.Final = (
    "github.event.pull_request.user.login == 'dependabot[bot]'"
)
HOSTED_CONDITION: typ.Final = f"({FORK_CONDITION} || {DEPENDABOT_CONDITION})"
#: A lane that is off the critical path is hosted for every pull request, and
#: keeps Ubicloud only for a push, a dispatch or a release.
PULL_REQUEST_CONDITION: typ.Final = "(github.event_name == 'pull_request')"
#: The lanes placed by `PULL_REQUEST_CONDITION`: the release wheel builds.
PULL_REQUEST_HOSTED: typ.Final = frozenset({
    ("build-wheels.yml", "build-linux"),
    ("build-wheels.yml", "verify-wheel-install"),
})
#: The one interpreter lane that stays on Ubicloud when a job pins its lanes:
#: the required coverage lane. Every other lane is hosted for every origin.
PINNED_LANE: typ.Final = "3.12"
LANE_PINNED_CONDITION: typ.Final = (
    f"(matrix.python-version != '{PINNED_LANE}' || "
    f"{FORK_CONDITION} || {DEPENDABOT_CONDITION})"
)

#: Every job that can land on Ubicloud: workflow, job, runner class and the
#: ceiling it states in minutes. The inventory is exact, so a new Ubicloud lane
#: without a ceiling, or a class or ceiling changed, fails until reviewed.
PLACEMENTS: typ.Final = (
    ("build-wheels.yml", "build-linux", "ubicloud-standard-4", 40),
    ("build-wheels.yml", "verify-wheel-install", "ubicloud-standard-4", 40),
    # 50 covered the API-boundary check, which builds its own release wheel on
    # the 3.12 lane on top of an already 37-minute gate run. Sixty adds the
    # Loom all-targets Clippy, which compiles every target again into its own
    # cold `target/loom`; the first gated pull requests reached the old
    # 40-minute ceiling on every leg (run 45275965962).
    # Only the 3.12 lane lands on Ubicloud; the others are hosted.
    ("ci.yml", "build-test", "ubicloud-standard-4", 60),
    # The baseline publisher runs only on a push to main, where the expression
    # falls through to Ubicloud: that is the cache store the pull-request
    # lanes restore the baseline from.
    ("coverage-main.yml", "coverage-baseline", "ubicloud-standard-2", 15),
)

#: The runner-selection shape: a condition, a quoted hosted arm and a quoted
#: other arm.
_SHAPE: typ.Final = re.compile(
    r"\$\{\{\s*(?P<condition>\(.+?\))\s*&&\s*'(?P<hosted>[^']*)'"
    r"\s*\|\|\s*'(?P<other>[^']*)'\s*\}\}"
)

type Origin = typ.Literal["push", "same-repository", "fork", "dependabot"]
ORIGINS: typ.Final[tuple[Origin, ...]] = (
    "push",
    "same-repository",
    "fork",
    "dependabot",
)
HOSTED_ORIGINS: typ.Final[frozenset[Origin]] = frozenset({"fork", "dependabot"})


def estate_expression(label: str) -> str:
    """Return the runner-selection expression for an Ubicloud `label`.

    Parameters
    ----------
    label
        The Ubicloud runner class a non-fork run selects.

    Returns
    -------
    str
        A `${{ ... }}` expression selecting `label` unless the run is a pull
        request from a fork, which falls back to the hosted pool.
    """
    return f"${{{{ {HOSTED_CONDITION} && '{HOSTED_LABEL}' || '{label}' }}}}"


def selected_runner(
    runs_on: object, origin: Origin, lane: str | None = None
) -> str | None:
    """Return the label a `runs-on` value selects for a run.

    Parameters
    ----------
    runs_on
        The job's `runs-on` value as parsed.
    origin
        The kind of run: a push or dispatch (no pull request), a pull request
        from this repository, or a pull request from a fork.
    lane
        The matrix interpreter lane, for an expression that pins Ubicloud to
        one lane. Ignored by the unpinned estate expression.

    Returns
    -------
    str | None
        The selected label, or None when the value is not the runner-selection
        shape. A literal label is not the shape: a lane that never falls back
        cannot serve a fork.
    """
    shape = _SHAPE.fullmatch(runs_on.strip()) if isinstance(runs_on, str) else None
    if shape is None:
        return None
    is_hosted = origin in HOSTED_ORIGINS
    if shape["condition"] == LANE_PINNED_CONDITION:
        is_hosted = is_hosted or lane is None or lane != PINNED_LANE
    elif shape["condition"] == PULL_REQUEST_CONDITION:
        is_hosted = origin != "push"
    elif shape["condition"] != HOSTED_CONDITION:
        return None
    return shape["hosted" if is_hosted else "other"]


def placement_faults(
    runs_on: object,
    label: str,
    lane: str | None = None,
    *,
    is_pull_request_hosted: bool = False,
) -> list[str]:
    """Return one entry per kind of run the expression places wrongly.

    Parameters
    ----------
    runs_on
        The job's `runs-on` value as parsed.
    label
        The Ubicloud runner class every non-fork run must select.
    lane
        The matrix interpreter lane being judged. A lane other than the pinned
        one must select the hosted pool for every origin.
    is_pull_request_hosted
        Whether the lane is hosted for every pull request, including one from
        this repository, and keeps `label` only for a push or a release.

    Returns
    -------
    list[str]
        Empty when a fork falls back to hosted and every other run is on
        `label`.
    """
    is_off_pinned_lane = lane is not None and lane != PINNED_LANE
    wanted = {
        "push": HOSTED_LABEL if is_off_pinned_lane else label,
        "same-repository": (
            HOSTED_LABEL if is_off_pinned_lane or is_pull_request_hosted else label
        ),
        "fork": HOSTED_LABEL,
        "dependabot": HOSTED_LABEL,
    }
    return [
        f"{origin} selects {selected_runner(runs_on, origin, lane)}, "
        f"wanted {wanted[origin]}"
        for origin in ORIGINS
        if selected_runner(runs_on, origin, lane) != wanted[origin]
    ]
