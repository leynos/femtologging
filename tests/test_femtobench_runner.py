"""Unit tests for the femtobench smoke command's dispatch contract.

`runner.main` has a finite command surface: smoke, help, a missing mode, and an
unknown option. These tests pin the dispatch rule: smoke invokes the stub
exactly once and writes the success line only after it returns, while help and
usage failures invoke it zero times. The subprocess suite
(`test_femtobench_cli.py`) covers the same contract through a real interpreter.
"""

from __future__ import annotations

import typing as typ

import pytest

from benchmarks.femtobench import runner
from tests._femtobench_support import SMOKE_SUCCESS_LINE

pytest_plugins = ("tests._femtobench_support",)

if typ.TYPE_CHECKING:
    from tests._femtobench_support import StubRecorder


def test_smoke_invokes_the_stub_once_then_reports_success(
    stub_recorder: StubRecorder, capsys: pytest.CaptureFixture[str]
) -> None:
    """The stub runs once, seeing no output, and the success line follows it.

    The recorder captures the standard output visible at the moment the stub
    ran, so an empty recorded entry proves the success line is written after
    the case returns rather than before it starts.
    """
    status = runner.main(["--smoke"])

    captured = capsys.readouterr()
    assert stub_recorder == [""], "smoke must invoke the stub once, before success"
    assert status == 0, "a passing smoke run must report success"
    assert captured.out == f"{SMOKE_SUCCESS_LINE}\n", (
        "smoke must print exactly the labelled no-measurements line"
    )
    assert not captured.err, "a passing smoke run writes no diagnostics"


def test_help_prints_usage_without_invoking_the_stub(
    stub_recorder: StubRecorder, capsys: pytest.CaptureFixture[str]
) -> None:
    """`--help` ends through argparse's successful ``SystemExit(0)``."""
    with pytest.raises(SystemExit) as exited:
        runner.main(["--help"])

    assert exited.value.code == 0, "--help is a successful request"
    assert stub_recorder == [], "help must never invoke the stub"
    assert "usage:" in capsys.readouterr().out.lower(), (
        "help must describe the command surface"
    )


@pytest.mark.parametrize(
    "argv",
    [
        pytest.param([], id="missing-mode"),
        pytest.param(["--nope"], id="unknown-option"),
        pytest.param(["--s"], id="abbreviated-option"),
    ],
)
def test_usage_failures_invoke_the_stub_zero_times(
    stub_recorder: StubRecorder, capsys: pytest.CaptureFixture[str], argv: list[str]
) -> None:
    """A missing or unknown option exits 2 and runs no case."""
    with pytest.raises(SystemExit) as exited:
        runner.main(argv)

    captured = capsys.readouterr()
    assert exited.value.code == 2, "usage errors exit with status 2"
    assert stub_recorder == [], "a usage error must never invoke the stub"
    assert not captured.out, "a usage error writes nothing to standard output"
    assert captured.err, "a usage error must explain itself on standard error"


def test_a_failing_stub_propagates_without_the_success_line(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """Unexpected stub exceptions propagate and never fake a pass."""

    def fail() -> None:
        """Raise the kind of unexpected failure the CLI does not catch."""
        message = "stub exploded"
        raise RuntimeError(message)

    monkeypatch.setattr("benchmarks.femtobench.cases.stub.run", fail)

    with pytest.raises(RuntimeError, match="stub exploded"):
        runner.main(["--smoke"])

    assert SMOKE_SUCCESS_LINE not in capsys.readouterr().out, (
        "a failing stub must print no success line"
    )
