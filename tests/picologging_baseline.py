r"""Run the migration guide's picologging examples on real picologging.

The picologging migration guide publishes two kinds of example. Target-side
fences run against femtologging in the ordinary suite. Source-side fences show
what an application wrote before migrating, so they must run against
picologging itself, which is deliberately not a project dependency: a normal
``pytest`` run must neither install it nor reach the network.

This module is the separate entry point that checks them. It loads each
``python-picologging`` fence through the shared loader, runs the exact
published body in an explicitly chosen interpreter, and compares the output
with the paired ``text`` fence, so a guide edit that breaks picologging fails
here rather than quietly misleading a reader.

Examples
--------
>>> import tests.picologging_baseline as baseline
>>> baseline.SOURCE_LANGUAGE
'python-picologging'
"""

from __future__ import annotations

import argparse
import dataclasses
import os
import subprocess  # ruff: ignore[suspicious-subprocess-import] the chosen interpreter runs published text
import sys
import tempfile
import typing as typ
from pathlib import Path

from tests.documentation_examples import PICOLOGGING_LANGUAGE as SOURCE_LANGUAGE
from tests.documentation_examples import DocumentedExample, load_documented_examples

if typ.TYPE_CHECKING:
    import collections.abc as cabc

OUTPUT_SUFFIX = "-output"
BASELINE_TIMEOUT_SECONDS = 25
#: The release the source-side examples were checked against. The guide's title
#: names the same release, so a bump has to change both.
PINNED_PICOLOGGING_VERSION = "0.9.3"
#: Every source-side identifier the guide may publish. Registering them is what
#: makes an unknown one a failure: the loader accepts any well-formed
#: identifier, and one outside this set has no baseline run behind it.
BASELINE_EXAMPLE_IDS: frozenset[str] = frozenset({
    "picologging-before-imports",
    "picologging-before-message",
    "picologging-before-handler",
    "picologging-before-handler-level",
    "picologging-before-config-boundary",
})
#: Non-Python fences in the guide that have a check elsewhere: the install
#: command is pinned by ``test_picologging_migration_install_pins_this_release``
#: rather than executed, because running it would install a package.
CHECKED_ELSEWHERE: frozenset[str] = frozenset({"picologging-migration-install"})


@dataclasses.dataclass(frozen=True, slots=True)
class BaselineFailure:
    """One source-side example whose published claim did not hold."""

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


def source_examples() -> list[DocumentedExample]:
    """Return every published source-side example, in document order.

    Returns
    -------
    list[DocumentedExample]
        The ``python-picologging`` fences across the loader's documents.
    """
    return [
        example
        for example in load_documented_examples()
        if example.language == SOURCE_LANGUAGE
    ]


def routing_failures() -> list[BaselineFailure]:
    """Return the ways the guide's source-side fences and checks disagree.

    Three disagreements matter. A published fence whose identifier is not
    registered has no baseline run behind it. A registered identifier the guide
    no longer publishes is stale. A ``picologging-before-*`` output fence with
    no matching fence is checked by neither runner.

    Returns
    -------
    list[BaselineFailure]
        One entry per disagreement, in a stable order.
    """
    published = {example.id for example in source_examples()}
    return (
        _mismatches(
            published - BASELINE_EXAMPLE_IDS, "source-side example is not registered"
        )
        + _mismatches(
            BASELINE_EXAMPLE_IDS - published, "registered but no longer published"
        )
        + _mismatches(
            _orphaned_output_ids(), "no source-side example produces this output"
        )
    )


def _mismatches(identifiers: cabc.Iterable[str], reason: str) -> list[BaselineFailure]:
    """Return one failure per identifier, in sorted order.

    Parameters
    ----------
    identifiers
        The offending identifiers.
    reason
        Why each one is a failure.

    Returns
    -------
    list[BaselineFailure]
        The failures, ordered by identifier so the report is stable.
    """
    return [BaselineFailure(name, reason) for name in sorted(identifiers)]


def _orphaned_output_ids() -> set[str]:
    """Return source-side output fences that pair with no published example.

    Returns
    -------
    set[str]
        The ``picologging-before-*-output`` identifiers with no matching fence.
    """
    descriptions = [example.id for example in source_examples()]
    produced = {f"{identifier}{OUTPUT_SUFFIX}" for identifier in descriptions}
    published_outputs = {
        example.id
        for example in load_documented_examples()
        if example.id.startswith("picologging-before-")
        and example.id.endswith(OUTPUT_SUFFIX)
    }
    return published_outputs - produced


def expected_output(identifier: str) -> DocumentedExample:
    """Return the published output fence paired with ``identifier``.

    Returns
    -------
    DocumentedExample
        The ``text`` fence named ``<identifier>-output``.

    Raises
    ------
    KeyError
        When no document publishes ``<identifier>-output``.
    """
    for example in load_documented_examples():
        if example.id == f"{identifier}{OUTPUT_SUFFIX}":
            return example
    raise KeyError(f"{identifier}{OUTPUT_SUFFIX}")


def minimal_environment(directory: Path) -> dict[str, str]:
    """Return the explicit environment a source-side example runs with.

    The child gets only what a fresh interpreter needs, built from a literal
    rather than copied from the parent, so a developer's shell cannot change
    the result: ``PATH`` for its own lookups, a UTF-8 locale, ``UTC``, and a
    ``HOME`` inside the disposable tree.

    Parameters
    ----------
    directory
        The example's working directory, also used as its ``HOME``.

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


def run_source_example(
    example: DocumentedExample, interpreter: str, cwd: Path
) -> subprocess.CompletedProcess[str]:
    """Run one published source-side example under ``interpreter``.

    Parameters
    ----------
    example
        The published source-side fence to execute.
    interpreter
        Path to the interpreter that has picologging installed. A relative
        path is made absolute against the current directory, because the child
        runs in ``cwd``. It is *not* resolved through symbolic links: a virtual
        environment's interpreter is a link to the base interpreter, and
        following it would leave the environment and its packages.
    cwd
        A disposable directory the example may write files into.

    Returns
    -------
    subprocess.CompletedProcess[str]
        The finished interpreter, with its captured output.
    """
    # ``Path.absolute()`` rather than ``resolve()``: the venv interpreter is a
    # symlink to the base interpreter, and following it would leave the
    # environment that has picologging installed.
    executable = Path(interpreter).absolute()
    return subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] runs the chosen interpreter on published example text
        [str(executable), "-I", "-c", example.body],
        capture_output=True,
        check=False,
        cwd=cwd,
        env=minimal_environment(cwd),
        text=True,
        timeout=BASELINE_TIMEOUT_SECONDS,
    )


def check_source_examples(interpreter: str, scratch: Path) -> list[BaselineFailure]:
    """Run every published source-side example and report what failed.

    Each example runs in its own directory under ``scratch`` so two examples
    writing the same file name cannot interfere, and every failure is collected
    rather than stopping at the first, because a guide edit usually breaks more
    than one claim and a report naming them all is easier to act on. A timeout
    is collected the same way, so one hung example still leaves the rest
    reported.

    Parameters
    ----------
    interpreter
        Path to the interpreter that has picologging installed.
    scratch
        A directory the example runs may write into.

    Returns
    -------
    list[BaselineFailure]
        One entry per example that did not exit cleanly or print what it
        published. An empty list means every claim held.
    """
    failures: list[BaselineFailure] = []
    for index, example in enumerate(source_examples()):
        directory = scratch / f"{index:02d}-{example.id}"
        directory.mkdir(parents=True, exist_ok=True)
        try:
            expected = expected_output(example.id)
        except KeyError:
            failures.append(BaselineFailure(example.id, "has no published output"))
            continue
        try:
            result = run_source_example(example, interpreter, directory)
        except subprocess.TimeoutExpired:
            # A hung example is one failed claim, not a reason to abandon the
            # rest of the report.
            failures.append(
                BaselineFailure(
                    example.id,
                    f"did not finish within {BASELINE_TIMEOUT_SECONDS:g}s",
                )
            )
            continue
        failures.extend(_compare(example, expected, result))
    return failures


def _compare(
    example: DocumentedExample,
    expected: DocumentedExample,
    result: subprocess.CompletedProcess[str],
) -> list[BaselineFailure]:
    """Return the failures for one finished source-side example."""
    if result.returncode != 0:
        return [
            BaselineFailure(
                example.id, f"exited {result.returncode}: {result.stderr.strip()}"
            )
        ]
    actual = result.stdout + result.stderr
    if actual != expected.body:
        return [
            BaselineFailure(
                example.id, f"printed {actual!r} but publishes {expected.body!r}"
            )
        ]
    return []


def main(argv: list[str] | None = None) -> int:
    """Run the baseline check and report its outcome.

    Parameters
    ----------
    argv
        The command line, defaulting to ``sys.argv[1:]``. ``--python`` names
        the interpreter that has picologging installed and is required, so the
        run never falls back to one without picologging.

    Returns
    -------
    int
        Zero when every source-side example matched its published output and
        the routing agreed.
    """
    parser = argparse.ArgumentParser(prog="tests.picologging_baseline")
    parser.add_argument("--python", required=True, dest="interpreter")
    parser.add_argument(
        "--scratch",
        default=None,
        help="Directory the examples run in. Defaults to a temporary one.",
    )
    arguments = parser.parse_args(argv)

    with tempfile.TemporaryDirectory(prefix="picologging-baseline-") as scratch:
        problems = check_source_examples(
            arguments.interpreter, Path(arguments.scratch or scratch)
        )
    problems += routing_failures()
    for problem in problems:
        print(f"FAIL {problem.describe()}")
    print(
        f"checked {len(source_examples())} source-side example(s) "
        f"on {PINNED_PICOLOGGING_VERSION}"
    )
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
