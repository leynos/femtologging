"""Shared pieces for the source-side picologging baseline run.

The runner in ``tests.picologging_baseline`` and the pin check in
``tests.picologging_baseline_pin`` both need the child timeout, the
pinned-version constants, the minimal environment, and the failure type. They
live here so neither module imports the other: the runner imports the pin check
and both import this module, which keeps the dependency graph acyclic.

Examples
--------
>>> PINNED_PICOLOGGING_VERSION
'0.9.3'
"""

from __future__ import annotations

import dataclasses
import os
import typing as typ

if typ.TYPE_CHECKING:
    from pathlib import Path

BASELINE_TIMEOUT_SECONDS = 25
#: The picologging release the source-side examples were checked against. The
#: guide's title names the same release, so a bump has to change both.
PINNED_PICOLOGGING_VERSION = "0.9.3"
#: The CPython minor line the source-side examples were checked against. The
#: probe reports the exact patch version it exercised.
PINNED_PYTHON_PREFIX = "3.12"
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
