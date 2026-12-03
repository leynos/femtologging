"""Contracts for the femtobench manifest, lockfile, and results tree.

The benchmark project is separate from the root project: a private application
with its own lockfile, whose competitors are an opt-in group. A drift in either
manifest fails here rather than at a command that silently resolves something
else.
"""

from __future__ import annotations

import subprocess  # ruff: ignore[suspicious-subprocess-import] - fixed git argv
import tomllib
import typing as typ

import pytest

from tests.conftest import REPOSITORY_ROOT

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


def test_manifest_declares_the_private_project() -> None:
    """The project is private, unpackaged, dependency-free, and pins both rivals."""
    document = _manifest()
    project = _table(document, "project")
    pins = dict(requirement.split("==") for requirement in _competitors())

    assert project["name"] == "femtobench", "the project must be named femtobench"
    assert project["version"] == "0.0.0", "a private project must not claim a release"
    assert _table(document, "tool")["uv"] == {"package": False}, "must not be installed"
    assert "build-system" not in document, "an unpackaged project needs no backend"
    assert project["dependencies"] == [], "no runtime dependencies belong here"
    assert project["requires-python"] == ">=3.12", "must match the package baseline"
    assert pins == COMPETITOR_PINS, "competitors must pin 0.9.3 and 0.8.0 exactly"


@pytest.mark.parametrize("name", sorted(COMPETITOR_PINS))
def test_lockfile_records_the_manifest_pin(name: str) -> None:
    """Each direct pin resolves to exactly the locked version."""
    locked = _locked_versions()

    assert locked.get(name) == COMPETITOR_PINS[name], (
        f"{name} must lock at {COMPETITOR_PINS[name]}, not {locked.get(name)}"
    )


def test_standard_library_is_not_a_distribution() -> None:
    """`logging` is tracked through the interpreter, never a lockfile or group."""
    assert "logging" not in _locked_versions(), "logging must not be locked"
    declared = [requirement.split("==")[0] for requirement in _competitors()]
    assert "logging" not in declared, "logging must not be a competitor"


def test_the_product_never_absorbs_a_competitor() -> None:
    """Neither root dependency list nor the root lock may name a competitor."""
    root = tomllib.loads((REPOSITORY_ROOT / "pyproject.toml").read_text("utf-8"))
    lock = tomllib.loads((REPOSITORY_ROOT / "uv.lock").read_text("utf-8"))
    locked = {
        typ.cast("str", entry["name"])
        for entry in typ.cast("list[object]", lock["package"])
        if isinstance(entry, dict) and "name" in entry
    }

    assert _table(root, "project")["dependencies"] == [], "root deps must stay empty"
    assert not (set(COMPETITOR_PINS) & locked), "root lock must stay competitor-free"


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
    assert not _is_ignored("benchmarks/uv.lock"), "benchmarks/uv.lock must be tracked"
    assert (BENCHMARKS / "results" / ".gitkeep").is_file(), (
        "the placeholder keeps the results directory in a checkout"
    )
