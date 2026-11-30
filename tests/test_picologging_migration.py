"""Contracts for the picologging migration guide and its example routing.

The guide publishes two kinds of fence. Target-side ``python`` examples run
against femtologging in the ordinary runner. Source-side ``python-picologging``
examples run against picologging, which the project does not depend on, so they
are checked by ``tests.picologging_baseline`` in a separate interpreter. These
tests hold the routing itself to account without needing picologging installed:
every source fence is registered, none reaches the target runner, and no output
fence falls between the two checks.
"""

from __future__ import annotations

import ast
import re
import sys
import tomllib
import typing as typ

import pytest

from tests import picologging_baseline as baseline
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
    from pathlib import Path

    from syrupy.assertion import SnapshotAssertion

GUIDE = "docs/picologging-migration-guide.md"
#: The target-side examples whose published output is also snapshotted. Only a
#: pair that prints something is listed: an example that asserts in place has
#: no diagnostic text to pin, and snapshotting its empty output would record
#: nothing. The snapshot turns a change to either side into a reviewed diff
#: rather than text a reader has to notice.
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
    assert not unmarked, f"fences without a tested-example marker: {unmarked}"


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


def test_an_unknown_source_identifier_is_reported(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A published source fence with no registered check fails the routing."""
    monkeypatch.setattr(
        baseline,
        "BASELINE_EXAMPLE_IDS",
        baseline.BASELINE_EXAMPLE_IDS - {SOURCE_EXAMPLES[0].id},
    )
    problems = [problem.describe() for problem in baseline.routing_failures()]
    assert any("not registered" in problem for problem in problems), (
        f"an unregistered source example was accepted: {problems}"
    )


def test_a_registered_but_unpublished_identifier_is_reported(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A registered identifier the guide dropped fails the routing."""
    monkeypatch.setattr(
        baseline,
        "BASELINE_EXAMPLE_IDS",
        baseline.BASELINE_EXAMPLE_IDS | {"picologging-before-retired"},
    )
    problems = [problem.describe() for problem in baseline.routing_failures()]
    assert any("no longer published" in problem for problem in problems), (
        f"a stale registration was accepted: {problems}"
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
    """No source-side example or output fence reaches the target runner."""
    target_outputs = {
        example.id
        for example in EXAMPLES
        if example.id.endswith(OUTPUT_SUFFIX)
        and example.id.removesuffix(OUTPUT_SUFFIX)
        not in {source.id for source in SOURCE_EXAMPLES}
    }
    leaked_examples = {example.id for example in SOURCE_EXAMPLES} & {
        example.id for example in EXAMPLES if example.language == "python"
    }
    leaked_outputs = {
        f"{example.id}{OUTPUT_SUFFIX}" for example in SOURCE_EXAMPLES
    } & target_outputs
    assert not leaked_examples, f"source examples in the target set: {leaked_examples}"
    assert not leaked_outputs, (
        f"source output fences in the target set: {leaked_outputs}"
    )


@pytest.mark.parametrize(
    "example", SOURCE_EXAMPLES, ids=[example.id for example in SOURCE_EXAMPLES]
)
def test_source_example_is_valid_python(example: DocumentedExample) -> None:
    """A source-side fence parses as Python, so a typo fails here not later."""
    ast.parse(example.body)
    assert example.body.strip(), f"{example.id} is empty"
    assert not example.body.startswith(" "), (
        f"{example.id} is indented; the body would run as an IndentedBlock"
    )


@pytest.mark.parametrize(
    "example", SOURCE_EXAMPLES, ids=[example.id for example in SOURCE_EXAMPLES]
)
def test_source_example_publishes_its_output(example: DocumentedExample) -> None:
    """Each source-side example publishes the output the baseline compares."""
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
    offenders = [
        example.id for example in SOURCE_EXAMPLES if "femtologging" in example.body
    ]
    assert not offenders, f"before examples that use the target: {offenders}"


def test_target_output_fences_pair_with_target_examples() -> None:
    """Every target ``-output`` fence names a target-side example."""
    source_ids = {example.id for example in SOURCE_EXAMPLES}
    known = {example.id for example in EXAMPLES}
    orphaned = [
        example.id
        for example in EXAMPLES
        if example.source == GUIDE
        and example.id.endswith(OUTPUT_SUFFIX)
        and example.id.removesuffix(OUTPUT_SUFFIX) not in source_ids
        and example.id.removesuffix(OUTPUT_SUFFIX) not in known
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


def test_snapshot_list_names_published_pairs() -> None:
    """Every snapshotted identifier is a target pair with a published output."""
    problems = []
    for identifier in SNAPSHOT_EXAMPLE_IDS:
        try:
            documented_example(f"{identifier}{OUTPUT_SUFFIX}")
        except KeyError:
            problems.append(identifier)
    assert not problems, f"snapshotted examples with no published output: {problems}"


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


# The stand-in is a POSIX shell script, which a native Windows process launch
# cannot execute, so these three tests skip there rather than failing before
# their child starts. No CI lane runs the suite on Windows.
only_on_posix = pytest.mark.skipif(
    sys.platform == "win32",
    reason="The stand-in interpreter is a POSIX shell script.",
)


@only_on_posix
def test_runner_reports_a_failing_example(tmp_path: Path) -> None:
    """A non-zero exit becomes a reported failure, not a pass."""
    interpreter = _stand_in_interpreter(tmp_path, "exit 3")
    failures = baseline.check_source_examples(interpreter, tmp_path)
    assert failures, "a non-zero exit must be reported"
    reasons = [failure.reason for failure in failures]
    assert all("exited 3" in reason for reason in reasons), (
        f"the exit status was not reported: {reasons}"
    )


@only_on_posix
def test_runner_reports_mismatched_output(tmp_path: Path) -> None:
    """Output that differs from the published text is a failure."""
    interpreter = _stand_in_interpreter(tmp_path, "printf 'not published\\n'")
    failures = baseline.check_source_examples(interpreter, tmp_path)
    assert failures, "differing output must be reported"
    reasons = [failure.reason for failure in failures]
    assert all("printed" in reason for reason in reasons), (
        f"the output mismatch was not reported: {reasons}"
    )


@only_on_posix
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


@only_on_posix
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
