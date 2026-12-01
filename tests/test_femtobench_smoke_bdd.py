"""Behavioural scenarios for the benchmark harness skeleton (6.1.1).

Each scenario runs the real command in an isolated checkout that holds only
the benchmark sources, so a passing scenario is evidence that the documented
root command works before any adapter, schema, or timing code exists. The
shared harness in :mod:`tests._femtobench_support` defines the copy and the
child interpreter, so these scenarios and the CLI suite cannot disagree about
what a checkout is.
"""

from __future__ import annotations

import dataclasses
import typing as typ
from pathlib import Path

from pytest_bdd import given, scenarios, then, when

from tests._femtobench_support import (
    RUNNER_ARGV,
    SMOKE_SUCCESS_LINE,
    checkout_with_benchmarks,
    result_artefacts,
    run_child,
)

# The fixtures that create the isolated checkout live beside this module;
# pytest only collects them from a conftest.
pytest_plugins = ("tests._femtobench_support",)

if typ.TYPE_CHECKING:
    import subprocess

# This module sits in `tests/`, so the feature files are its own directory.
FEATURES = Path(__file__).resolve().parent / "features"

scenarios(str(FEATURES / "femtobench_smoke.feature"))


@dataclasses.dataclass(slots=True)
class SmokeContext:
    """Hold the checkout, its results snapshot, and the finished run."""

    checkout: Path
    results: Path
    before: tuple[str, ...]
    completed: subprocess.CompletedProcess[str] | None = None


@given("a checkout with the benchmark skeleton", target_fixture="smoke_context")
def checkout_with_skeleton(tmp_path: Path) -> SmokeContext:
    """Create an isolated checkout holding only the benchmark sources."""
    checkout = checkout_with_benchmarks(tmp_path)
    results = checkout / "benchmarks" / "results"
    return SmokeContext(
        checkout=checkout, results=results, before=result_artefacts(results)
    )


@when("the smoke command runs from the repository root")
def run_the_smoke_command(smoke_context: SmokeContext) -> None:
    """Run the documented smoke command from the checkout root."""
    smoke_context.completed = run_child(smoke_context.checkout, *RUNNER_ARGV, "--smoke")


@when("the runner is invoked with an unknown option")
def run_with_an_unknown_option(smoke_context: SmokeContext) -> None:
    """Run the runner with an option the command does not define."""
    smoke_context.completed = run_child(smoke_context.checkout, *RUNNER_ARGV, "--nope")


def _completed(smoke_context: SmokeContext) -> subprocess.CompletedProcess[str]:
    """Return the finished run, failing if the scenario skipped its step."""
    completed = smoke_context.completed
    assert completed is not None, "the scenario must run the command first"
    return completed


@then("the process succeeds with the labelled stub success line")
def process_succeeds(smoke_context: SmokeContext) -> None:
    """Confirm the run exits 0 with the exact line and no error text."""
    completed = _completed(smoke_context)
    assert completed.returncode == 0, completed.stderr
    assert completed.stdout == f"{SMOKE_SUCCESS_LINE}\n", (
        f"expected exactly {SMOKE_SUCCESS_LINE!r}, got {completed.stdout!r}"
    )
    assert not completed.stderr, "a passing smoke run must write no diagnostics"


@then("no benchmark result artefact is written")
def no_result_artefact(smoke_context: SmokeContext) -> None:
    """Confirm the results tree is exactly as it was before the run."""
    assert result_artefacts(smoke_context.results) == smoke_context.before, (
        "the smoke command must not write a benchmark result"
    )


@then("the process exits with usage status 2")
def process_exits_with_usage(smoke_context: SmokeContext) -> None:
    """Confirm a usage error exits 2 and explains itself on stderr."""
    completed = _completed(smoke_context)
    assert completed.returncode == 2, (
        f"expected usage status 2, got {completed.returncode}"
    )
    assert completed.stderr, "a usage error must explain itself on standard error"


@then("no stub success line is emitted")
def no_success_line(smoke_context: SmokeContext) -> None:
    """Confirm the failing run never reaches the success message."""
    completed = _completed(smoke_context)
    assert SMOKE_SUCCESS_LINE not in completed.stdout, (
        "a rejected invocation must not report a passing stub"
    )
