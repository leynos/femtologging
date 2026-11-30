"""Verify the source-side baseline interpreter before trusting its output.

The migration guide's Before examples were checked against one picologging
release on one CPython line. Printing those versions as constants would claim
the pin without checking it, so this module asks the chosen interpreter what it
actually has and reports a mismatch as a failure.

Keep it separate from ``tests.picologging_baseline``: the runner already sits
near the repository's 400-line module limit, and the pin check has its own
concern and its own tests.

Examples
--------
>>> PINNED_PICOLOGGING_VERSION
'0.9.3'
"""

from __future__ import annotations

import subprocess  # ruff: ignore[suspicious-subprocess-import] probes a chosen interpreter
import tempfile
from pathlib import Path

from tests.picologging_baseline_support import (
    BASELINE_TIMEOUT_SECONDS,
    PINNED_PICOLOGGING_VERSION,
    PINNED_PYTHON_PREFIX,
    UNKNOWN_VERSION,
    BaselineFailure,
    minimal_environment,
)


def probe_interpreter(interpreter: str) -> tuple[str, str]:
    """Return the interpreter's picologging and CPython versions.

    The versions are read from the child rather than assumed, so a run reports
    what it actually exercised.

    Parameters
    ----------
    interpreter
        Path to the interpreter to probe. It is made absolute without resolving
        symbolic links, because a virtual environment's interpreter is a link
        to the base interpreter and following it would leave the environment.

    Returns
    -------
    tuple[str, str]
        The installed picologging version and the child's CPython version, each
        ``"unknown"`` when the probe could not run.
    """
    probe = "\n".join((
        "import platform, picologging",
        'print("picologging", picologging.__version__)',
        'print("cpython", platform.python_version())',
    ))
    with tempfile.TemporaryDirectory(prefix="picologging-probe-") as scratch:
        result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] probes a chosen interpreter
            [str(Path(interpreter).absolute()), "-I", "-c", probe],
            capture_output=True,
            check=False,
            cwd=scratch,
            env=minimal_environment(Path(scratch)),
            text=True,
            timeout=BASELINE_TIMEOUT_SECONDS,
        )
    if result.returncode != 0:
        return (UNKNOWN_VERSION, UNKNOWN_VERSION)
    found: dict[str, str] = {}
    for line in result.stdout.splitlines():
        name, _, value = line.partition(" ")
        if name in {"picologging", "cpython"} and value:
            found[name] = value.strip()
    return (
        found.get("picologging", UNKNOWN_VERSION),
        found.get("cpython", UNKNOWN_VERSION),
    )


def check_pin(interpreter: str) -> list[BaselineFailure]:
    """Report a mismatch between the installed versions and the pinned ones.

    Parameters
    ----------
    interpreter
        Path to the interpreter that should have the pinned versions.

    Returns
    -------
    list[BaselineFailure]
        One entry per version that differs from its pin. An unreadable
        interpreter reports both, because neither pin was established.
    """
    picologging_version, python_version = probe_interpreter(interpreter)
    failures = []
    if picologging_version != PINNED_PICOLOGGING_VERSION:
        failures.append(
            BaselineFailure(
                "picologging",
                f"installed version {picologging_version} is not the pinned "
                f"{PINNED_PICOLOGGING_VERSION}",
            )
        )
    if not python_version.startswith(PINNED_PYTHON_PREFIX):
        failures.append(
            BaselineFailure(
                "cpython",
                f"version {python_version} is not {PINNED_PYTHON_PREFIX}.x",
            )
        )
    return failures
