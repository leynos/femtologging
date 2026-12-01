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
import tomllib
import typing as typ

import pytest

from tests import picologging_baseline as baseline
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
    assert not leaked_outputs, (
        f"source output fences in the target set: {leaked_outputs}"
    )


def test_target_runner_rejects_a_source_example(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """The target output test refuses a source-side example it is handed.

    This pins the guard inside ``test_published_output_matches_its_example``
    rather than only the set construction around it.
    """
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
