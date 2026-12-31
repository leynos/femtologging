"""Hold the Rust test targets to the Cargo arguments their caller passes.

The trunk cache warm-up passes ``CARGO_TEST_FLAGS=--no-run`` so that these
targets compile and run nothing. A target that dropped the variable would still
pass, but would run its tests.
"""

from __future__ import annotations

import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] runs a fixed make
import typing as typ
from pathlib import Path

import pytest

ROOT: typ.Final[Path] = Path(__file__).resolve().parents[1]


@pytest.mark.parametrize(
    "target",
    ["lint-rust-test-docs", "test-rust-no-default", "test-rust-log-compat"],
)
def test_the_target_passes_cargo_test_flags_to_cargo(target: str) -> None:
    """``make -n`` shows the caller's arguments on the ``cargo test`` command."""
    make = shutil.which("make")
    if make is None:
        pytest.skip("make is not installed")
    # ruff: ignore[subprocess-without-shell-equals-true] the argument vector is
    # fixed here and the executable is resolved above
    result = subprocess.run(
        [make, "-n", "-B", target, "CARGO_TEST_FLAGS=--no-run"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert result.returncode == 0, f"make -n {target} failed:\n{result.stderr}"
    commands = result.stdout.replace("\\\n", " ").splitlines()
    cargo = [line for line in commands if " test --manifest-path " in line]
    assert len(cargo) == 1, f"expected one cargo test command, found {cargo}"
    assert "--no-run" in cargo[0], f"{target} drops CARGO_TEST_FLAGS: {cargo[0]}"
