"""Shared harness and fixtures for the femtobench smoke checks.

The benchmark harness lives outside the ``femtologging`` wheel and has no
runtime dependencies, so its smoke contract is checked by running it as a
subprocess from a checkout that contains the benchmark sources and nothing
else. This module owns the copy, the child environment, the results snapshot,
and the two fixtures, and the CLI and BDD suites register it as a plugin so
they cannot drift into two different checkouts. It is a plugin rather than a
``conftest`` because the root conftest imports the compiled extension, which
these dependency-free checks must not need.
"""

from __future__ import annotations

import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] - fixed child interpreter argv
import sys
from pathlib import Path

import pytest

REPOSITORY_ROOT = Path(__file__).resolve().parents[1]
BENCHMARKS_SOURCE = REPOSITORY_ROOT / "benchmarks"

#: The child arguments that run the benchmark command line.
RUNNER_ARGV: tuple[str, ...] = ("-m", "benchmarks.femtobench.runner")

#: The one line a successful smoke run writes, exactly as the plan accepts it.
SMOKE_SUCCESS_LINE = "femtobench smoke: stub passed (no measurements)"

#: Seconds the child may run. Environment preparation is outside this budget.
CHILD_TIMEOUT_SECONDS = 10

#: Directories a checkout may hold but the benchmark sources do not own.
_GENERATED_DIRECTORIES = (".venv", "__pycache__", ".ruff_cache", ".pytest_cache")

#: The results tree is generated output; the checkout gets an empty copy.
_RESULTS_DIRECTORY = "results"

_GITKEEP = ".gitkeep"

#: What the stub recorder observed, one entry per invocation.
type StubRecorder = list[str]


def checkout_with_benchmarks(destination: Path) -> Path:
    """Copy the benchmark sources into *destination* and return the checkout.

    Only files the repository owns are copied: caches, virtual environments,
    and the generated results tree are left behind, so the checkout cannot
    satisfy an import the benchmark sources do not declare.

    Returns
    -------
    Path
        The checkout root, holding ``benchmarks/`` and nothing else.

    Examples
    --------
    >>> import tempfile
    >>> with tempfile.TemporaryDirectory() as scratch:
    ...     root = checkout_with_benchmarks(Path(scratch))
    ...     (root / "benchmarks" / "femtobench" / "runner.py").is_file()
    True
    """
    checkout = destination / "checkout"
    shutil.copytree(
        BENCHMARKS_SOURCE,
        checkout / "benchmarks",
        ignore=shutil.ignore_patterns(
            *_GENERATED_DIRECTORIES, "*.pyc", _RESULTS_DIRECTORY
        ),
    )
    results = checkout / "benchmarks" / _RESULTS_DIRECTORY
    results.mkdir()
    (results / _GITKEEP).write_text("", encoding="utf-8")
    return checkout


def result_artefacts(results: Path) -> tuple[str, ...]:
    """Return the results directory's contents as sorted relative paths.

    Returns
    -------
    tuple[str, ...]
        Every path below *results*, relative to it.
    """
    return tuple(sorted(str(path.relative_to(results)) for path in results.rglob("*")))


def run_child(checkout: Path, *arguments: str) -> subprocess.CompletedProcess[str]:
    """Run the checkout's interpreter with the isolated child configuration.

    The child is a plain interpreter with ``-S`` (no site loading) and ``-B``
    (no bytecode writes), started from the checkout root so that ``-m``
    resolves ``benchmarks`` from the copy rather than an installed package. Its
    environment is built explicitly, without ``PYTHONPATH``, so the parent's
    import path cannot leak in.

    Returns
    -------
    subprocess.CompletedProcess[str]
        The finished child, with its captured text output.
    """
    return subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] - fixed argv
        [sys.executable, "-B", "-S", *arguments],
        capture_output=True,
        check=False,
        cwd=checkout,
        encoding="utf-8",
        env={
            "LC_ALL": "C.UTF-8",
            "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONIOENCODING": "utf-8",
        },
        errors="replace",
        timeout=CHILD_TIMEOUT_SECONDS,
    )


@pytest.fixture
def femtobench_checkout(tmp_path: Path) -> Path:
    """Return an isolated checkout that holds only the benchmark sources."""
    return checkout_with_benchmarks(tmp_path)


@pytest.fixture
def stub_recorder(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> StubRecorder:
    """Replace the stub case with a recorder and return what it observed.

    Each entry is the standard output visible at the moment the stub ran, so an
    empty entry proves the invocation happened and no success line preceded it.

    Returns
    -------
    StubRecorder
        One entry per invocation, holding the output visible at the time.
    """
    observed: StubRecorder = []

    def record_invocation() -> None:
        """Record one invocation and the standard output visible then."""
        observed.append(capsys.readouterr().out)

    monkeypatch.setattr("benchmarks.femtobench.cases.stub.run", record_invocation)
    return observed
