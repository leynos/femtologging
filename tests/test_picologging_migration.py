"""Contracts for the migration guide, its routing, and the baseline runner.

The guide publishes two kinds of fence. Target-side ``python`` examples run
against femtologging in the ordinary runner. Source-side ``python-picologging``
examples run against picologging, which the project does not depend on, so they
are checked by ``tests.picologging_baseline`` in a separate interpreter. These
tests hold the routing itself to account without needing picologging installed:
every source fence is registered, none reaches the target runner, and no output
fence falls between the two checks. The rest covers what the runner does when
it executes one, and whether it states the interpreter it actually used.
"""

from __future__ import annotations

import ast
import re
import sys
import tomllib
import typing as typ
from unittest import mock

import pytest

from tests import picologging_baseline as baseline
from tests import picologging_baseline_support as baseline_support
from tests import test_documentation_examples as target_examples
from tests.documentation_examples import (
    DOCUMENTS,
    PICOLOGGING_LANGUAGE,
    REPOSITORY_ROOT,
    DocumentedExample,
    documented_example,
    load_documented_examples,
    read_document,
    unmarked_fences,
)

if typ.TYPE_CHECKING:
    import collections.abc as cabc
    from pathlib import Path

    from syrupy.assertion import SnapshotAssertion

GUIDE = "docs/picologging-migration-guide.md"
#: The target pairs whose printed output is snapshotted. Only pairs that print
#: something are listed; snapshotting an empty string records nothing.
SNAPSHOT_EXAMPLE_IDS = (
    "picologging-after-message",
    "picologging-after-config-boundary",
    "picologging-after-shutdown",
    "picologging-after-drops",
)
EXAMPLES = load_documented_examples()
SOURCE_EXAMPLES = [
    example for example in EXAMPLES if example.language == PICOLOGGING_LANGUAGE
]
OUTPUT_SUFFIX = "-output"


def test_guide_is_registered_with_the_loader() -> None:
    """The guide is a loaded document that publishes examples."""
    assert GUIDE in DOCUMENTS, "the migration guide must be a loaded document"
    assert any(example.source == GUIDE for example in EXAMPLES), (
        "the guide publishes no examples the loader can see"
    )


def test_guide_marks_every_fence() -> None:
    """Every fence in the guide carries a tested-example marker."""
    unmarked = unmarked_fences(GUIDE, read_document(GUIDE))
    assert not unmarked, f"fences without a marker: {unmarked}"


@pytest.mark.parametrize("identifier", sorted(baseline.BASELINE_EXAMPLE_IDS))
def test_registered_source_example_exists(identifier: str) -> None:
    """Every registered identifier names a source-side fence in the guide."""
    example = documented_example(identifier)
    assert example.language == PICOLOGGING_LANGUAGE, (
        f"{identifier} is registered as source-side but is a {example.language} fence"
    )
    assert example.source == GUIDE, f"{identifier} belongs in {GUIDE}"


def test_source_examples_and_checks_agree() -> None:
    """Registration, publication, and output pairing all agree."""
    problems = [problem.describe() for problem in baseline.routing_failures()]
    assert not problems, f"routing disagreements: {problems}"


@pytest.mark.parametrize(
    ("adjust", "expected"),
    [
        pytest.param(
            lambda registered: registered - {SOURCE_EXAMPLES[0].id},
            "not registered",
            id="unregistered-source",
        ),
        pytest.param(
            lambda registered: registered | {"picologging-before-retired"},
            "no longer published",
            id="stale-registration",
        ),
    ],
)
def test_registration_mismatch_is_reported(
    adjust: cabc.Callable[[frozenset[str]], frozenset[str]],
    expected: str,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A registration that disagrees with the guide fails the routing.

    The two directions are the same defect seen from each side, so they share
    one case table: a published fence with no registration, and a registration
    with no published fence.
    """
    monkeypatch.setattr(
        baseline, "BASELINE_EXAMPLE_IDS", adjust(baseline.BASELINE_EXAMPLE_IDS)
    )
    problems = [problem.describe() for problem in baseline.routing_failures()]
    assert any(expected in problem for problem in problems), (
        f"a {expected} registration was accepted: {problems}"
    )


def test_an_orphaned_source_output_fence_is_reported(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A source ``-output`` fence with no example fails the routing."""
    orphan = f"{SOURCE_EXAMPLES[0].id}-orphan{OUTPUT_SUFFIX}"
    original = baseline.load_documented_examples

    def with_orphan() -> list[DocumentedExample]:
        """Return the published examples plus one orphaned output fence."""
        return [
            *original(),
            DocumentedExample(orphan, "text", "text\n", GUIDE, 1),
        ]

    monkeypatch.setattr(baseline, "load_documented_examples", with_orphan)
    problems = [problem.describe() for problem in baseline.routing_failures()]
    assert any("no source-side example produces" in problem for problem in problems), (
        f"an orphaned source output fence was accepted: {problems}"
    )


def test_a_source_pair_is_never_sent_to_the_target_runner() -> None:
    """No source-side example or output fence reaches the target runner.

    The assertion is made against the sets the target module itself builds, not
    a reconstruction, so a regression in its routing is caught here.
    """
    leaked_examples = {example.id for example in SOURCE_EXAMPLES} & {
        example.id for example in target_examples.PYTHON_EXAMPLES
    }
    leaked_outputs = {f"{example.id}{OUTPUT_SUFFIX}" for example in SOURCE_EXAMPLES} & {
        output.id for output in target_examples.OUTPUT_EXAMPLES
    }
    assert not leaked_examples, f"source examples in the target set: {leaked_examples}"
    assert not leaked_outputs, f"source outputs in target set: {leaked_outputs}"


def test_target_runner_rejects_a_source_example(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """The target test refuses a source-side example, pinning its guard."""
    source = SOURCE_EXAMPLES[0]
    output = DocumentedExample(f"{source.id}{OUTPUT_SUFFIX}", "text", "x\n", GUIDE, 1)
    monkeypatch.setattr(
        target_examples, "documented_example", lambda _identifier: source
    )
    with pytest.raises(AssertionError, match="must be a target-side python fence"):
        target_examples.test_published_output_matches_its_example(output, tmp_path)


@pytest.mark.parametrize(
    "example", SOURCE_EXAMPLES, ids=[example.id for example in SOURCE_EXAMPLES]
)
def test_source_example_is_publishable(example: DocumentedExample) -> None:
    """A source-side fence parses as Python and publishes its own output.

    A typo then fails here rather than in the baseline run, and an example
    without an output fence cannot go unchecked.
    """
    ast.parse(example.body)
    assert example.body.strip(), f"{example.id} is empty"
    assert not example.body.startswith(" "), (
        f"{example.id} is indented; the body would run as an IndentedBlock"
    )
    expected = baseline.expected_output(example.id)
    assert expected.language == "text", f"{expected.id} should be a text fence"
    assert expected.body.strip(), f"{expected.id} publishes no output"


def test_install_command_pins_this_release() -> None:
    """The guide installs the exact pre-release that ``uv.lock`` records."""
    install = documented_example("picologging-migration-install")
    requirement = re.search(r'"femtologging==(?P<version>[^"]+)"', install.body)
    assert requirement is not None, "the install command pins no version"
    lock = tomllib.loads((REPOSITORY_ROOT / "uv.lock").read_text(encoding="utf-8"))
    released = next(
        package["version"]
        for package in lock["package"]
        if package["name"] == "femtologging"
    )
    assert requirement["version"] == released, (
        f"the guide pins {requirement['version']}, not the release {released}"
    )


def test_no_source_example_imports_femtologging() -> None:
    """A before example shows the application before migrating, not after."""
    offenders = [e.id for e in SOURCE_EXAMPLES if "femtologging" in e.body]
    assert not offenders, f"before examples that use the target: {offenders}"


def test_target_output_fences_pair_with_target_examples() -> None:
    """Every target ``-output`` fence names a target-side example."""
    source_ids = {e.id for e in SOURCE_EXAMPLES}
    known = {e.id for e in EXAMPLES}
    orphaned = [
        e.id
        for e in EXAMPLES
        if e.source == GUIDE
        and e.id.endswith(OUTPUT_SUFFIX)
        and e.id.removesuffix(OUTPUT_SUFFIX) not in source_ids | known
    ]
    assert not orphaned, f"output fences with no example: {orphaned}"


@pytest.mark.parametrize("identifier", SNAPSHOT_EXAMPLE_IDS)
def test_target_example_diagnostics_match_snapshot(
    identifier: str, snapshot: SnapshotAssertion
) -> None:
    """A target example's printed diagnostics are pinned by a snapshot.

    The published ``-output`` fence is the reader's contract; the snapshot is
    the reviewer's, because it turns an unnoticed edit into a diff. Only
    deterministic output is snapshotted, which is why every listed example
    prints a fixed string rather than a timestamp or a path.
    """
    example = documented_example(identifier)
    assert example.language == "python", (
        f"{identifier} must be a target-side fence to have a target snapshot"
    )
    expected = documented_example(f"{identifier}-output")
    assert expected.body == snapshot, f"{identifier} drifted from its snapshot"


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
    total = len(SOURCE_EXAMPLES)
    assert f"checked {total - 1}/{total}" in printed, f"miscounted: {printed}"


def test_probe_reports_a_non_cpython_implementation_as_unknown(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A non-CPython interpreter fails the CPython pin rather than passing it."""
    support = typ.cast("typ.Any", baseline_support)
    completed = mock.Mock(
        returncode=0, stdout="picologging 0.9.3\nimplementation PyPy\nversion 3.12\n"
    )
    monkeypatch.setattr(
        support, "subprocess", mock.Mock(run=mock.Mock(return_value=completed))
    )
    picologging_version, python_version = support.probe_interpreter("python")
    assert picologging_version == "0.9.3", f"wrong version: {picologging_version}"
    assert python_version == support.UNKNOWN_VERSION, f"PyPy passed: {python_version}"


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
@pytest.mark.parametrize(
    ("script", "expected"),
    [
        pytest.param("exit 3", "exited 3", id="non-zero-exit"),
        pytest.param("printf 'not published\\n'", "printed", id="mismatched-output"),
    ],
)
def test_runner_reports_a_bad_example(
    tmp_path: Path, script: str, expected: str
) -> None:
    """A bad run becomes a reported failure, not a pass.

    A non-zero exit and output that differs from the published fence are the
    two ways an example can fail, so they share one case table.
    """
    interpreter = _stand_in_interpreter(tmp_path, script)
    failures = baseline.check_source_examples(interpreter, tmp_path)
    assert failures, f"a {expected} run must be reported"
    reasons = [failure.reason for failure in failures]
    assert all(expected in reason for reason in reasons), (
        f"the {expected} failure was not reported: {reasons}"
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


def _fixed_expectation(body: str) -> cabc.Callable[[str], DocumentedExample]:
    """Return a stand-in ``expected_output`` that always publishes ``body``."""
    return lambda identifier: DocumentedExample(identifier, "text", body, GUIDE, 1)


@POSIX_ONLY
def test_runner_isolates_repeated_runs(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A second run into the same scratch directory still passes.

    The stand-in appends and prints the line count, so a reused directory
    would report 2 on the second run; isolation keeps both at 1.
    """
    interpreter = _stand_in_interpreter(
        tmp_path, "printf 'x\\n' >> out.log; wc -l < out.log | tr -d ' '"
    )
    monkeypatch.setattr(baseline, "expected_output", _fixed_expectation("1\n"))
    scratch = tmp_path / "scratch"
    scratch.mkdir()
    first = baseline.check_source_examples(interpreter, scratch)
    second = baseline.check_source_examples(interpreter, scratch)
    assert not first, f"the first run failed: {first}"
    assert not second, f"the second run reused the first run's output: {second}"


@POSIX_ONLY
def test_runner_accepts_matching_output(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A run that prints the published output passes cleanly."""
    monkeypatch.setattr(baseline, "expected_output", _fixed_expectation("ok\n"))
    interpreter = _stand_in_interpreter(tmp_path, "printf 'ok\\n'")
    failures = baseline.check_source_examples(interpreter, tmp_path)
    assert not failures, f"a matching run reported failures: {failures}"
