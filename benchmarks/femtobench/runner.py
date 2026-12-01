"""Command-line entry point for the femtobench harness.

The runner owns dispatch only. It parses the requested mode, invokes the case
that implements it, and prints the one line that describes the outcome. It does
not measure, time, or persist anything: results, adapters, and comparison live
in later roadmap steps (6.1.2 to 6.1.5).

The command surface is deliberately finite while the harness is a skeleton:

- ``--smoke`` runs the dependency-free stub case and prints a success line.
- ``--help`` prints usage and succeeds.
- Anything else is a usage error that exits 2 and runs no case.

``--help`` and usage errors leave ``main`` through argparse's ``SystemExit``;
the ``__main__`` guard turns that into the process status, and the tests assert
the status a caller observes. A case that raises is not caught: the exception
propagates, so a failure can never print the success line.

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
    """Return the parser describing the runner's whole command surface.

    Returns
    -------
    argparse.ArgumentParser
        A parser whose single option is required, so omitting it is a usage
        error rather than an implicit default run.

    Examples
    --------
    >>> _build_parser().parse_args(["--smoke"]).smoke
    True
    """
    parser = argparse.ArgumentParser(
        prog=_PROGRAM,
        description="Drive femtobench benchmark cases from a repository checkout.",
        # Abbreviations would make `--s` a silent alias for `--smoke`, so an
        # option the command does not document would dispatch a case instead
        # of failing as a usage error.
        allow_abbrev=False,
    )
    parser.add_argument(
        "--smoke",
        action="store_true",
        required=True,
        help=(
            "run the dependency-free stub case; this measures nothing and "
            "writes no result"
        ),
    )
    return parser


def main(argv: cabc.Sequence[str] | None = None) -> int:
    """Run the requested femtobench mode and return the process status.

    Parameters
    ----------
    argv
        Arguments to parse, excluding the program name. ``None`` reads the
        process arguments, which is what the ``__main__`` guard uses.

    Returns
    -------
    int
        ``0`` when the requested case completed. ``--help`` and usage errors
        raise argparse's ``SystemExit`` before this point, which the
        ``__main__`` guard turns into the process status.

    Examples
    --------
    >>> main(["--smoke"])
    femtobench smoke: stub passed (no measurements)
    0
    """
    # argparse exits through SystemExit for --help and usage errors, so the
    # parse is the only statement before dispatch that can end the call.
    _build_parser().parse_args(argv)
    stub.run()
    print(SMOKE_SUCCESS_MESSAGE)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
