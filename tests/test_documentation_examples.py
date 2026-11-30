"""Verify every example published in femtologging's user-facing documents.

Python examples run, exactly as published, in a fresh interpreter whose
working directory is an empty temporary directory, so file handlers in the
examples never touch the repository. Every other fence is matched to the check
that verifies it; a fence with no check fails the suite rather than going
untested.
"""

from __future__ import annotations

import ast
import re
import tomllib
import typing as typ

import pytest

from tests.documentation_examples import (
    DOCUMENTS,
    PICOLOGGING_LANGUAGE,
    REPOSITORY_ROOT,
    DocumentedExample,
    documented_example,
    load_documented_examples,
    read_document,
    run_example,
    unmarked_fences,
)
from tests.picologging_baseline import CHECKED_ELSEWHERE

if typ.TYPE_CHECKING:
    from pathlib import Path

EXAMPLES = load_documented_examples()
PYTHON_EXAMPLES = [example for example in EXAMPLES if example.language == "python"]
# Source-side migration fences name picologging, which the project does not
# depend on. They run through ``tests.picologging_baseline`` against a separate
# interpreter, so the ordinary target-side runner must never pick one up.
SOURCE_EXAMPLE_IDS = {
    example.id for example in EXAMPLES if example.language == PICOLOGGING_LANGUAGE
}
OUTPUT_SUFFIX = "-output"
# rust_extension/build.rs writes each marked Rust fence in the users' guide to
# tests/generated/<id>.rs, and an integration test include!s it, so `cargo
# test` compiles and exercises the published text. build.rs reads only the
# users' guide, so a Rust example anywhere else would go unchecked.
RUST_GUIDE = "docs/users-guide.md"
RUST_INTEGRATION_TESTS = REPOSITORY_ROOT / "rust_extension" / "tests"
# Mermaid diagrams are rendered and validated by `make nixie`.
NIXIE_LANGUAGES = {"mermaid"}
# Installation commands are published for copying; their checks pin them to
# the release they install instead of running them.
INSTALL_PAIRS = (
    ("readme-install-pip", "guide-install-pip"),
    ("readme-install-uv", "guide-install-uv"),
)
SOURCE_INSTALL = "guide-install-source"
PINNED_INSTALL = "migration-install"


def _has_outcome_assertion(code: str) -> bool:
    """Return whether ``code`` contains an executable ``assert`` statement."""
    return any(isinstance(node, ast.Assert) for node in ast.walk(ast.parse(code)))


def _released_version() -> str:
    """Return the normalized package version recorded in ``uv.lock``."""
    lock = tomllib.loads((REPOSITORY_ROOT / "uv.lock").read_text(encoding="utf-8"))
    return next(
        package["version"]
        for package in lock["package"]
        if package["name"] == "femtologging"
    )


def _source_ids() -> set[str]:
    """Return the published source-side identifiers and their output fences.

    These are every ``python-picologging`` fence, not only the registered ones.
    They are excluded from the target runner either way, so including them all
    here is what keeps a source pair out of it. Registration is enforced
    separately by ``tests.picologging_baseline.routing_failures()``, which
    reports a published source identifier with no baseline run behind it, so an
    unregistered fence fails that test rather than gaining an exemption from
    this one.

    Returns
    -------
    set[str]
        The source-side identifiers plus their paired ``-output`` identifiers.
    """
    return SOURCE_EXAMPLE_IDS | {
        f"{identifier}{OUTPUT_SUFFIX}" for identifier in SOURCE_EXAMPLE_IDS
    }


def _verified_ids() -> set[str]:
    """Return the identifiers of every non-Python example with a check.

    A source-side example and its paired ``-output`` fence are checked by
    ``tests.picologging_baseline`` against real picologging, not by the target
    runner, so both identifiers are listed here: the baseline run is their
    check.

    Returns
    -------
    set[str]
        The identifiers a test or external tool is responsible for checking.
    """
    source_ids = _source_ids()
    target_outputs = {
        example.id
        for example in EXAMPLES
        if example.language == "text"
        and example.id.endswith(OUTPUT_SUFFIX)
        and example.id not in source_ids
    }
    return (
        {identifier for pair in INSTALL_PAIRS for identifier in pair}
        | target_outputs
        | {example.id for example in EXAMPLES if _is_otherwise_checked(example)}
        | source_ids
        | set(CHECKED_ELSEWHERE)
        | {SOURCE_INSTALL, PINNED_INSTALL}
    )


def _is_otherwise_checked(example: DocumentedExample) -> bool:
    """Report whether a fence is checked by a tool other than the loader.

    Parameters
    ----------
    example
        The published fence to classify.

    Returns
    -------
    bool
        ``True`` for Rust examples, which integration tests compile, and
        Mermaid diagrams, which ``make nixie`` renders.
    """
    return example.language == "rust" or example.language in NIXIE_LANGUAGES


@pytest.mark.parametrize(
    "example", PYTHON_EXAMPLES, ids=[example.id for example in PYTHON_EXAMPLES]
)
def test_published_python_example_runs(
    example: DocumentedExample, tmp_path: Path
) -> None:
    """Each Python example runs cleanly and checks its own outcome."""
    assert _has_outcome_assertion(example.body), (
        f"{example.source}:{example.line}: {example.id} has no outcome check"
    )
    result = run_example(example, tmp_path)
    assert result.returncode == 0, (
        f"{example.source}:{example.line}: {example.id} failed\n"
        f"stdout:\n{result.stdout}\nstderr:\n{result.stderr}"
    )


# A source-side ``-output`` fence pairs with a picologging example that the
# target interpreter cannot run, so it is checked by the baseline run instead.
OUTPUT_EXAMPLES = [
    example
    for example in EXAMPLES
    if example.id.endswith(OUTPUT_SUFFIX)
    and example.id.removesuffix(OUTPUT_SUFFIX) not in SOURCE_EXAMPLE_IDS
]


@pytest.mark.parametrize(
    "output", OUTPUT_EXAMPLES, ids=[example.id for example in OUTPUT_EXAMPLES]
)
def test_published_output_matches_its_example(
    output: DocumentedExample, tmp_path: Path
) -> None:
    """An ``<id>-output`` fence shows exactly what example ``<id>`` prints."""
    assert output.language == "text", f"{output.id} should be a text fence"
    example = documented_example(output.id.removesuffix(OUTPUT_SUFFIX))
    assert example.language == "python", (
        f"{example.id} must be a target-side python fence; a source-side pair "
        "belongs to tests.picologging_baseline"
    )
    result = run_example(example, tmp_path)
    assert result.stdout + result.stderr == output.body, (
        f"{output.source}:{output.line}: output differs from {example.id}"
    )


@pytest.mark.parametrize("document", DOCUMENTS)
def test_every_fence_is_marked(document: str) -> None:
    """Every fence in a published document is a tested example.

    The shared loader only reports unmarked fences, so this is where the style
    guide's rule that every user-facing fence is tested is enforced.
    """
    unmarked = unmarked_fences(document, read_document(document))
    assert not unmarked, f"fences without a tested-example marker: {unmarked}"


def test_every_published_example_has_a_check() -> None:
    """No fence may be published without a check that exercises it."""
    unverified = [
        f"{example.source}:{example.line} {example.id} ({example.language})"
        for example in EXAMPLES
        if example.language != "python" and example.id not in _verified_ids()
    ]
    assert not unverified, f"examples without a check: {unverified}"


def test_rust_examples_are_compiled_by_integration_tests() -> None:
    """Every Rust example is generated by build.rs and included by a test."""
    rust_examples = [example for example in EXAMPLES if example.language == "rust"]
    misplaced = [
        example.id for example in rust_examples if example.source != RUST_GUIDE
    ]
    assert not misplaced, f"build.rs reads only {RUST_GUIDE}: {misplaced}"
    tests = "\n".join(
        path.read_text(encoding="utf-8")
        for path in sorted(RUST_INTEGRATION_TESTS.glob("*.rs"))
    )
    missing = [
        example.id
        for example in rust_examples
        if f'include!("generated/{example.id.replace("-", "_")}.rs")' not in tests
    ]
    assert not missing, f"Rust examples no integration test compiles: {missing}"


@pytest.mark.parametrize(("readme_id", "guide_id"), INSTALL_PAIRS)
def test_install_commands_request_this_release(readme_id: str, guide_id: str) -> None:
    """The README and guide install the same, current, pre-release."""
    readme = documented_example(readme_id)
    guide = documented_example(guide_id)
    assert readme.body == guide.body, f"{readme_id} and {guide_id} disagree"
    requirement = re.search(r'"femtologging>=(?P<version>[^"]+)"', readme.body)
    assert requirement is not None, f"{readme_id} names no version requirement"
    assert requirement["version"] == _released_version(), (
        f"{readme_id} requests {requirement['version']}, not the release in uv.lock"
    )


def test_source_install_builds_with_maturin() -> None:
    """The documented source install relies on the maturin build backend."""
    example = documented_example(SOURCE_INSTALL)
    pyproject = tomllib.loads(
        (REPOSITORY_ROOT / "pyproject.toml").read_text(encoding="utf-8")
    )
    assert pyproject["build-system"]["build-backend"] == "maturin", (
        "the source install assumes the maturin build backend"
    )
    assert "pip install ." in example.body, "source install must build this checkout"


def test_migration_install_pins_this_release() -> None:
    """The migration guide pins the exact pre-release it describes."""
    example = documented_example(PINNED_INSTALL)
    expected = f'"femtologging=={_released_version()}"'
    assert expected in example.body, f"{PINNED_INSTALL} should pin {expected}"
