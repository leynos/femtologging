"""Shared pieces for the source-side picologging baseline run.

The runner in ``tests.picologging_baseline`` needs four things from here: the
child timeout and pinned-version constants, the failure type, the minimal
explicit child environment, and the check that the chosen interpreter really
has the pinned picologging and CPython versions. They live in one module so the
runner stays acyclic and under the repository's 400-line module limit.

Examples
--------
>>> PINNED_PICOLOGGING_VERSION
'0.9.3'
"""

from __future__ import annotations

import dataclasses
import os
import subprocess  # ruff: ignore[suspicious-subprocess-import] probes a chosen interpreter
import tempfile
from pathlib import Path

BASELINE_TIMEOUT_SECONDS = 25
#: The picologging release the source-side examples were checked against. The
#: guide's title names the same release, so a bump has to change both.
PINNED_PICOLOGGING_VERSION = "0.9.3"
#: The CPython minor line the source-side examples were checked against. The
#: probe reports the exact patch version it exercised.
PINNED_PYTHON_MINOR = "3.12"
UNKNOWN_VERSION = "unknown"


@dataclasses.dataclass(frozen=True, slots=True)
class BaselineFailure:
    """One source-side claim that did not hold."""

    example_id: str
    reason: str

    def describe(self) -> str:
        """Return the failure as one report line.

        Returns
        -------
        str
            The identifier and the reason, separated by a colon.
        """
        return f"{self.example_id}: {self.reason}"


def minimal_environment(directory: Path) -> dict[str, str]:
    """Return the explicit environment a source-side example runs with.

    The child gets only what a fresh interpreter needs, built from a literal
    rather than copied from the parent, so a developer's shell cannot change
    the result: ``PATH`` for its own lookups, a UTF-8 locale, ``UTC``, and a
    ``HOME`` inside the disposable tree.

    Parameters
    ----------
    directory
        The child's working directory, also used as its ``HOME``.

    Returns
    -------
    dict[str, str]
        The complete environment for the child process.
    """
    return {
        "PATH": os.defpath,
        "HOME": str(directory),
        "LANG": "C.UTF-8",
        "LC_ALL": "C.UTF-8",
        "TZ": "UTC",
        "PYTHONDONTWRITEBYTECODE": "1",
    }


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
        "import platform, sys, picologging",
        'print("picologging", picologging.__version__)',
        'print("implementation", platform.python_implementation())',
        'print("version", "{}.{}".format(*sys.version_info[:2]))',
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
        if name in {"picologging", "implementation", "version"} and value:
            found[name] = value.strip()
    if found.get("implementation") != "CPython":
        # The pin is a CPython pin; another implementation is not it, whatever
        # version number it reports.
        return (found.get("picologging", UNKNOWN_VERSION), UNKNOWN_VERSION)
    return (
        found.get("picologging", UNKNOWN_VERSION),
        found.get("version", UNKNOWN_VERSION),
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
    if python_version != PINNED_PYTHON_MINOR:
        failures.append(
            BaselineFailure(
                "cpython",
                f"version {python_version} is not {PINNED_PYTHON_MINOR}",
            )
        )
    return failures
