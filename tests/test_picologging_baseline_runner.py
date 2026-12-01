"""Contracts for the source-side baseline runner's execution and reporting.

``tests/test_picologging_migration`` covers the guide, the routing between
source-side and target-side fences, and the published examples. This module
covers what the runner does when it executes them: how it reports a failure, a
timeout, a mismatch, or a success, and whether it states the interpreter it
actually used.

Examples
--------
>>> import tests.test_picologging_baseline_runner as runner_tests
>>> runner_tests.POSIX_ONLY is not None
True
"""

from __future__ import annotations

import sys
import typing as typ
from unittest import mock

import pytest

from tests import picologging_baseline as baseline
from tests import picologging_baseline_support as baseline_support
from tests.documentation_examples import PICOLOGGING_LANGUAGE, load_documented_examples

if typ.TYPE_CHECKING:
    from pathlib import Path

SOURCE_EXAMPLES = [
    example
    for example in load_documented_examples()
    if example.language == PICOLOGGING_LANGUAGE
]
OUTPUT_SUFFIX = "-output"

# The stand-in is a POSIX shell script, which a native Windows process launch
# cannot execute, so these tests skip there rather than failing before their
# child starts. No CI lane runs the suite on Windows.
POSIX_ONLY = pytest.mark.skipif(
    sys.platform == "win32",
    reason="The stand-in interpreter is a POSIX shell script.",
)


def test_entry_point_reports_only_successful_examples(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    """A failed example is not also reported as ``OK``."""
    monkeypatch.setattr(baseline, "probe_interpreter", lambda _: ("0.9.3", "3.12"))
    monkeypatch.setattr(baseline, "check_pin", lambda _: [])
    monkeypatch.setattr(baseline, "routing_failures", lambda: [])
    failing = SOURCE_EXAMPLES[0].id
    monkeypatch.setattr(
        baseline,
        "check_source_examples",
        lambda *_: [baseline.BaselineFailure(failing, "exited 1")],
    )
    baseline.main(["--python", str(tmp_path / "unused")])
    printed = capsys.readouterr().out
    assert f"OK   {failing}" not in printed, "a failed example was also reported OK"
    assert f"FAIL {failing}" in printed, "the failure was not reported"
    assert f"checked {len(SOURCE_EXAMPLES) - 1}/{len(SOURCE_EXAMPLES)}" in printed, (
        f"the summary miscounted: {printed}"
    )


def test_probe_reports_a_non_cpython_implementation_as_unknown(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A non-CPython interpreter fails the CPython pin rather than passing it."""
    fake_output = "picologging 0.9.3\nimplementation PyPy\nversion 3.12\n"
    support = typ.cast("typ.Any", baseline_support)

    completed = mock.Mock(returncode=0, stdout=fake_output)
    fake_subprocess = mock.Mock(run=mock.Mock(return_value=completed))
    monkeypatch.setattr(support, "subprocess", fake_subprocess)
    picologging_version, python_version = support.probe_interpreter("python")
    assert picologging_version == "0.9.3", (
        f"the picologging version was not reported: {picologging_version}"
    )
    assert python_version == support.UNKNOWN_VERSION, (
        f"a non-CPython interpreter was reported as {python_version}"
    )


def test_baseline_environment_is_minimal() -> None:
    """The baseline child gets an explicit environment, not the parent's."""
    environment = baseline.minimal_environment(typ.cast("Path", "/scratch"))
    assert "PATH" in environment, "a child interpreter needs a PATH"
    assert "PYTHONPATH" not in environment, (
        "inheriting PYTHONPATH would let the developer's shell change the run"
    )
    unexpected = {
        key
        for key in environment
        if key.startswith("PYTHON") and key != "PYTHONDONTWRITEBYTECODE"
    }
    assert not unexpected, f"only the bytecode override may be set: {unexpected}"


def _stand_in_interpreter(tmp_path: Path, script: str) -> str:
    """Return an executable stand-in interpreter with ``script`` as its body."""
    interpreter = tmp_path / "stand-in-python"
    interpreter.write_text(f"#!/bin/sh\n{script}\n", encoding="utf-8")
    interpreter.chmod(0o755)
    return str(interpreter)


@POSIX_ONLY
def test_runner_reports_a_failing_example(tmp_path: Path) -> None:
    """A non-zero exit becomes a reported failure, not a pass."""
    interpreter = _stand_in_interpreter(tmp_path, "exit 3")
    failures = baseline.check_source_examples(interpreter, tmp_path)
    assert failures, "a non-zero exit must be reported"
    reasons = [failure.reason for failure in failures]
    assert all("exited 3" in reason for reason in reasons), (
        f"the exit status was not reported: {reasons}"
    )


@POSIX_ONLY
def test_runner_reports_mismatched_output(tmp_path: Path) -> None:
    """Output that differs from the published text is a failure."""
    interpreter = _stand_in_interpreter(tmp_path, "printf 'not published\\n'")
    failures = baseline.check_source_examples(interpreter, tmp_path)
    assert failures, "differing output must be reported"
    reasons = [failure.reason for failure in failures]
    assert all("printed" in reason for reason in reasons), (
        f"the output mismatch was not reported: {reasons}"
    )


@POSIX_ONLY
def test_runner_reports_a_timeout_and_continues(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """One hung example is reported without abandoning the others.

    The timeout is injected rather than waited out, so the test pins the
    collection behaviour without a 25-second pause per example.
    """
    monkeypatch.setattr(baseline, "BASELINE_TIMEOUT_SECONDS", 0.01)
    interpreter = _stand_in_interpreter(tmp_path, "sleep 5")
    failures = baseline.check_source_examples(interpreter, tmp_path)
    reported = [failure.example_id for failure in failures]
    assert set(reported) == {example.id for example in SOURCE_EXAMPLES}, (
        f"a timeout must not hide the other examples: {reported}"
    )
    reasons = [failure.reason for failure in failures]
    assert all("did not finish within" in reason for reason in reasons), (
        f"the timeout was not reported: {reasons}"
    )


@POSIX_ONLY
def test_runner_accepts_matching_output(tmp_path: Path) -> None:
    """A run that prints each published output passes cleanly.

    The stand-in echoes a file planted in the directory the runner creates, so
    the comparison is shown to accept a match as well as reject a mismatch.
    """
    scratch = tmp_path / "scratch"
    for index, example in enumerate(SOURCE_EXAMPLES):
        directory = scratch / f"{index:02d}-{example.id}"
        directory.mkdir(parents=True)
        expected = baseline.expected_output(example.id)
        (directory / "published").write_text(expected.body, encoding="utf-8")
    interpreter = _stand_in_interpreter(tmp_path, "cat ./published")
    failures = baseline.check_source_examples(interpreter, scratch)
    assert not failures, f"a matching run reported failures: {failures}"
