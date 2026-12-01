"""Subprocess tests for the runner's isolation and exit contract.

The checkout holds only the benchmark sources, so a smoke run that succeeds
proves the stub imports neither the product nor a competitor; the results tree
is compared before and after to prove nothing is written.
"""

from __future__ import annotations

import typing as typ

import pytest

from tests.conftest import (
    RUNNER_ARGV,
    SMOKE_SUCCESS_LINE,
    result_artefacts,
    run_child,
)

if typ.TYPE_CHECKING:
    from pathlib import Path

    from syrupy import SnapshotAssertion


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
    assert SMOKE_SUCCESS_LINE not in completed.stdout, f"{case} must not claim success"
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
    assert SMOKE_SUCCESS_LINE not in completed.stdout, "import must print nothing"


def test_isolation_check_detects_a_product_import(femtobench_checkout: Path) -> None:
    """A seeded ``femtologging`` import fails, so the passing case is evidence."""
    stub = femtobench_checkout / "benchmarks" / "femtobench" / "cases" / "stub.py"
    stub.write_text(
        "import femtologging\n\n\ndef run() -> None:\n    pass\n", encoding="utf-8"
    )

    completed = run_child(femtobench_checkout, *RUNNER_ARGV, "--smoke")

    assert completed.returncode != 0, (
        "the child must fail to import femtologging in an isolated checkout"
    )
    assert SMOKE_SUCCESS_LINE not in completed.stdout, "a failed import prints nothing"
