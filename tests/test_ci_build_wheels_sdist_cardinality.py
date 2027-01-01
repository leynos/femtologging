"""Exercise the reusable wheel workflow's source-distribution count check."""

from __future__ import annotations

import re
import sys
import typing as typ

import pytest
import yaml

from tests.make_contract_helpers import (
    mapping,
    objects,
    repo_root,
    sole_workflow_step,
    workflow_job,
)
from tests.release_workflow_helpers import run_bash, step_environment

if typ.TYPE_CHECKING:
    from pathlib import Path

WORKFLOW = ".github/workflows/build-wheels.yml"
JOB = "verify-wheel-install"
STEP = "Check source distribution cardinality"

pytestmark = pytest.mark.skipif(
    sys.platform == "win32",
    reason="The checked-in cardinality step runs with Bash on Linux.",
)


def _run_with_count(tmp_path: Path, count: int) -> tuple[int, str, str]:
    """Run the checked-in sdist count step with ``count`` tarballs."""
    directory = tmp_path / "dist"
    directory.mkdir()
    (directory / "femtologging-cp312-manylinux_x86_64.whl").touch()
    for index in range(count):
        (directory / f"femtologging-0.1.{index}.tar.gz").touch()
    environment = {
        **step_environment(WORKFLOW, JOB, STEP),
        "GITHUB_OUTPUT": str(tmp_path / "github-output"),
    }
    result = run_bash(
        str(sole_workflow_step(WORKFLOW, JOB, STEP)["run"]), tmp_path, environment
    )
    return result.returncode, result.stdout, result.stderr


def test_zero_sdists_fails_with_the_fixed_message(tmp_path: Path) -> None:
    """A missing sdist must fail in pull-request CI."""
    code, _, stderr = _run_with_count(tmp_path, 0)
    assert code != 0, "A missing sdist must fail in pull-request CI."
    assert "Expected exactly one sdist, found none." in stderr, (
        "A missing sdist must fail in pull-request CI."
    )


def test_one_sdist_passes(tmp_path: Path) -> None:
    """A single sdist is accepted alongside native wheels."""
    code, stdout, stderr = _run_with_count(tmp_path, 1)
    assert code == 0, f"{stdout}{stderr}"


def test_two_sdists_fail_with_the_fixed_message(tmp_path: Path) -> None:
    """Duplicate sdists must fail in pull-request CI."""
    code, _, stderr = _run_with_count(tmp_path, 2)
    assert code != 0, "Duplicate sdists must fail in pull-request CI."
    assert "Expected exactly one sdist, found multiple." in stderr, (
        "Duplicate sdists must fail in pull-request CI."
    )


def test_sdist_build_installs_the_pinned_rust_toolchain() -> None:
    """The host-side Maturin backend uses the repository toolchain pin."""
    steps = objects(
        workflow_job(WORKFLOW, "build-linux").get("steps"),
        subject="build-linux steps",
    )
    setup = sole_workflow_step(
        WORKFLOW, "build-linux", "Install the pinned Rust toolchain for the sdist"
    )
    assert re.fullmatch(
        r"leynos/shared-actions/\.github/actions/setup-rust@[0-9a-f]{40}",
        str(setup.get("uses")),
    ), "The sdist builder installs the Rust toolchain through setup-rust."
    assert setup.get("if") == "matrix.arch == 'x86_64'", (
        "Only the Linux x86_64 leg builds the sdist."
    )

    step_names = [step.get("name") for step in steps]
    setup_index = step_names.index("Install the pinned Rust toolchain for the sdist")
    sdist_index = step_names.index("Build the source distribution")
    assert setup_index < sdist_index, (
        "The pinned Rust toolchain is available before the sdist build."
    )
