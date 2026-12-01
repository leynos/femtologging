"""Subprocess tests for the benchmark runner's isolation and exit contract.

The acceptance command is a real process, so these tests run one. The checkout
holds only the benchmark sources: no ``femtologging`` package and no compiled
extension, and the child runs with ``-S`` and ``-B``. A smoke run that still
succeeds therefore proves the stub imports neither the product nor a competitor,
and the results directory is compared before and after to prove the run writes
no artefact.
"""

from __future__ import annotations

import typing as typ

import pytest

from tests._femtobench_support import (
    RUNNER_ARGV,
    SMOKE_SUCCESS_LINE,
    result_artefacts,
    run_child,
)

# The checkout fixture is registered from this module; pytest collects fixtures
# from plugins and conftests only.
pytest_plugins = ("tests._femtobench_support",)

if typ.TYPE_CHECKING:
    from pathlib import Path

    from syrupy import SnapshotAssertion


@pytest.mark.parametrize(
    "arguments",
    [
        pytest.param(["--smoke"], id="smoke"),
        pytest.param(["--help"], id="help"),
    ],
)
def test_repeated_runs_are_byte_identical(
    femtobench_checkout: Path, arguments: list[str]
) -> None:
    """The same command produces identical status and output twice."""
    first = run_child(femtobench_checkout, *RUNNER_ARGV, *arguments)
    second = run_child(femtobench_checkout, *RUNNER_ARGV, *arguments)

    assert (first.returncode, first.stdout, first.stderr) == (
        second.returncode,
        second.stdout,
        second.stderr,
    ), "the same command must produce identical output twice"


def test_smoke_succeeds_without_the_product_and_writes_no_result(
    femtobench_checkout: Path, snapshot: SnapshotAssertion
) -> None:
    """The stub runs isolated, prints the labelled line, and persists nothing."""
    results = femtobench_checkout / "benchmarks" / "results"
    before = result_artefacts(results)

    completed = run_child(femtobench_checkout, *RUNNER_ARGV, "--smoke")

    assert completed.returncode == 0, completed.stderr
    assert not completed.stderr, "a passing smoke run writes no diagnostics"
    assert completed.stdout == snapshot, "the smoke success text must not drift"
    assert completed.stdout == f"{SMOKE_SUCCESS_LINE}\n", (
        "the smoke command must print exactly the labelled line"
    )
    assert result_artefacts(results) == before, (
        "a smoke run must not write a benchmark result artefact"
    )


@pytest.mark.parametrize(
    ("arguments", "case"),
    [
        pytest.param(["--not-a-mode"], "unknown option", id="unknown-option"),
        # `--s` is an abbreviation of `--smoke`; it must not be accepted.
        pytest.param(["--s"], "abbreviated option", id="abbreviated-option"),
        pytest.param([], "missing mode", id="missing-mode"),
    ],
)
def test_usage_errors_exit_two_without_claiming_success(
    femtobench_checkout: Path, arguments: list[str], case: str
) -> None:
    """A missing or unknown mode exits 2 and names the problem."""
    completed = run_child(femtobench_checkout, *RUNNER_ARGV, *arguments)

    assert completed.returncode == 2, f"{case} must exit 2: {completed.stderr}"
    assert SMOKE_SUCCESS_LINE not in completed.stdout, (
        f"{case} must not emit the stub success line"
    )
    assert completed.stderr, f"{case} must explain itself on standard error"


def test_help_succeeds_and_names_the_smoke_flag(femtobench_checkout: Path) -> None:
    """`--help` exits 0 and documents the only implemented mode."""
    completed = run_child(femtobench_checkout, *RUNNER_ARGV, "--help")

    assert completed.returncode == 0, completed.stderr
    assert "--smoke" in completed.stdout, "help must name the --smoke flag"


def test_importing_the_runner_does_not_dispatch(femtobench_checkout: Path) -> None:
    """Importing the module must not run the CLI or emit the success line."""
    completed = run_child(
        femtobench_checkout,
        "-c",
        "import benchmarks.femtobench.runner as runner\n"
        "assert callable(runner.main), 'main must be importable'\n",
    )

    assert completed.returncode == 0, completed.stderr
    assert SMOKE_SUCCESS_LINE not in completed.stdout, (
        "importing the runner must not print the success line"
    )


def test_isolation_check_detects_a_product_import(femtobench_checkout: Path) -> None:
    """A seeded ``femtologging`` import makes the smoke run fail, as it must.

    This is the negative control for the isolation claim: the child fails when
    it imports the product, so the passing case above is evidence rather than a
    vacuous success.
    """
    stub = femtobench_checkout / "benchmarks" / "femtobench" / "cases" / "stub.py"
    stub.write_text(
        "import femtologging\n\n\ndef run() -> None:\n    pass\n", encoding="utf-8"
    )

    completed = run_child(femtobench_checkout, *RUNNER_ARGV, "--smoke")

    assert completed.returncode != 0, (
        "the child must fail to import femtologging in an isolated checkout"
    )
    assert SMOKE_SUCCESS_LINE not in completed.stdout, (
        "a failed import must not print the success line"
    )
