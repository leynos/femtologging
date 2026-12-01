"""Command-line entry point for the femtobench harness.

The runner parses the requested mode, invokes the case that implements it, and
prints the one line describing the outcome. It measures and persists nothing:
results, adapters, and comparison belong to later roadmap steps. ``--help`` and
usage errors leave through argparse's ``SystemExit``, which the ``__main__``
guard turns into the process status; a raising case is not caught, so a failure
can never print the success line.

Examples
--------
>>> main(["--smoke"])
femtobench smoke: stub passed (no measurements)
0
"""

from __future__ import annotations

import argparse
import sys
import typing as typ

from benchmarks.femtobench.cases import stub

if typ.TYPE_CHECKING:
    import collections.abc as cabc

#: The label every passing smoke run prints. It states that nothing was
#: measured, so a passing stub can never be mistaken for a benchmark result.
SMOKE_SUCCESS_MESSAGE = "femtobench smoke: stub passed (no measurements)"

_PROGRAM = "python -m benchmarks.femtobench.runner"


def _build_parser() -> argparse.ArgumentParser:
    """Return the parser describing the runner's whole command surface."""
    parser = argparse.ArgumentParser(
        prog=_PROGRAM,
        description="Drive femtobench benchmark cases from a repository checkout.",
        # Without this, `--s` would silently abbreviate to `--smoke` and
        # dispatch a case instead of failing as a usage error.
        allow_abbrev=False,
    )
    parser.add_argument(
        "--smoke",
        action="store_true",
        required=True,
        help="run the dependency-free stub case; this measures and writes nothing",
    )
    return parser


def main(argv: cabc.Sequence[str] | None = None) -> int:
    """Run the requested femtobench mode and return the process status.

    Returns
    -------
    int
        ``0`` once the requested case completed.

    Examples
    --------
    >>> main(["--smoke"])
    femtobench smoke: stub passed (no measurements)
    0
    """
    _build_parser().parse_args(argv)
    stub.run()
    print(SMOKE_SUCCESS_MESSAGE)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
