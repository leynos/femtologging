"""Contracts for the femtobench project manifest, lockfile, and result tree.

The benchmark project is deliberately separate from the root project: a private
application with its own lockfile, whose competitors are an opt-in dependency
group rather than production dependencies. These tests parse the manifests with
the standard library and check the lockfile records the same direct pins, so a
drift fails here instead of at a command that silently resolves something else.
"""

from __future__ import annotations

import subprocess  # ruff: ignore[suspicious-subprocess-import] - fixed git argv
import tomllib
import typing as typ

import pytest

from tests._femtobench_support import REPOSITORY_ROOT

BENCHMARKS = REPOSITORY_ROOT / "benchmarks"
COMPETITOR_PINS: typ.Final = {"picologging": "0.9.3", "loguru": "0.8.0"}

type Table = dict[str, object]


def _manifest() -> Table:
    """Return the parsed benchmark manifest."""
    return tomllib.loads((BENCHMARKS / "pyproject.toml").read_text(encoding="utf-8"))


def _table(parent: Table, key: str) -> Table:
    """Return a nested TOML table, failing if the key is not a table."""
    value = parent[key]
    assert isinstance(value, dict), f"{key} must be a TOML table"
    return typ.cast("Table", value)


def _competitors() -> list[str]:
    """Return the competitor requirements declared in the manifest."""
    groups = _table(_manifest(), "dependency-groups")
    declared = groups["competitors"]
    assert isinstance(declared, list), "competitors must be a dependency group"
    return [typ.cast("str", entry) for entry in declared]


def _locked_versions() -> dict[str, str]:
    """Return the version each locked package records, keyed by name."""
    document = tomllib.loads((BENCHMARKS / "uv.lock").read_text(encoding="utf-8"))
    packages = document["package"]
    assert isinstance(packages, list), "uv.lock must record a package array"
    return {
        typ.cast("str", entry["name"]): typ.cast("str", entry["version"])
        for entry in packages
        if isinstance(entry, dict) and "name" in entry and "version" in entry
    }


def test_manifest_is_a_private_unpackaged_project() -> None:
    """The benchmark project is local tooling, not a distribution."""
    document = _manifest()
    project = _table(document, "project")

    assert project["name"] == "femtobench", "the project must be named femtobench"
    assert project["version"] == "0.0.0", "a private project must not claim a release"
    assert _table(document, "tool")["uv"] == {"package": False}, (
        "the project must set tool.uv.package = false so nothing is installed"
    )
    assert "build-system" not in document, "an unpackaged project needs no backend"


def test_manifest_has_no_runtime_dependencies() -> None:
    """Competitors are opt-in; the stub needs nothing installed."""
    project = _table(_manifest(), "project")

    assert project["dependencies"] == [], (
        "the benchmark project must declare no runtime dependencies"
    )
    assert project["requires-python"] == ">=3.12", (
        "the benchmark project must match the package's own baseline"
    )


def test_competitors_are_pinned_in_an_opt_in_group() -> None:
    """Both competitors are exactly pinned in the ``competitors`` group."""
    pins = dict(requirement.split("==") for requirement in _competitors())

    assert pins == COMPETITOR_PINS, (
        "the competitors group must pin picologging==0.9.3 and loguru==0.8.0"
    )


@pytest.mark.parametrize("name", sorted(COMPETITOR_PINS))
def test_lockfile_records_the_manifest_pin(name: str) -> None:
    """Each direct pin resolves to exactly the locked version."""
    locked = _locked_versions()

    assert locked.get(name) == COMPETITOR_PINS[name], (
        f"{name} must lock at {COMPETITOR_PINS[name]}, not {locked.get(name)}"
    )


def test_standard_library_is_not_a_distribution() -> None:
    """`logging` is tracked through the interpreter, never a lockfile."""
    assert "logging" not in _locked_versions(), (
        "logging is part of the standard library and must not be locked"
    )
    assert all(
        requirement.split("==")[0] != "logging" for requirement in _competitors()
    ), "logging must not be declared as a competitor"


def test_root_project_keeps_an_empty_runtime_dependency_list() -> None:
    """The benchmark project must not leak a dependency into the product."""
    root = tomllib.loads((REPOSITORY_ROOT / "pyproject.toml").read_text("utf-8"))

    assert _table(root, "project")["dependencies"] == [], (
        "the root project must keep an empty runtime dependency list"
    )


def test_the_root_lock_does_not_absorb_competitors() -> None:
    """Competitor pins must not reach the root project's resolution."""
    document = tomllib.loads((REPOSITORY_ROOT / "uv.lock").read_text("utf-8"))
    root_names = {
        typ.cast("str", entry["name"])
        for entry in typ.cast("list[object]", document["package"])
        if isinstance(entry, dict) and "name" in entry
    }

    assert not (set(COMPETITOR_PINS) & root_names), (
        "the root uv.lock must not resolve the benchmark competitors"
    )


def _is_ignored(relative: str) -> bool:
    """Return whether Git ignores a repository-relative path."""
    completed = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] - fixed argv
        ["git", "check-ignore", "--no-index", "-q", "--", relative],  # ruff: ignore[start-process-with-partial-path] - git
        capture_output=True,
        check=False,
        cwd=REPOSITORY_ROOT,
        text=True,
    )
    assert completed.returncode in {0, 1}, completed.stderr
    return completed.returncode == 0


def test_results_tree_keeps_generated_output_out_of_git() -> None:
    """Everything under the results tree is ignored except its placeholder."""
    assert _is_ignored("benchmarks/results/smoke.json"), (
        "a generated benchmark result must be ignored"
    )
    assert not _is_ignored("benchmarks/results/.gitkeep"), (
        "the results placeholder must stay tracked"
    )
    assert not _is_ignored("benchmarks/uv.lock"), (
        "benchmarks/uv.lock must not be ignored"
    )
    assert (BENCHMARKS / "results" / ".gitkeep").is_file(), (
        "the placeholder is what keeps the results directory in a checkout"
    )
