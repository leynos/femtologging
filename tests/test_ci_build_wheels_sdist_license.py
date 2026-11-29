"""Exercise the wheel workflow's check that the sdist carries its license files.

PyPI rejects a source distribution whose ``PKG-INFO`` names a ``License-File``
the archive does not contain. The 0.2.0b1 release lost its sdist that way:
maturin named ``LICENSE`` in the metadata without packing it. These tests run
the checked-in member check against small synthetic sdists, and pin the
``pyproject.toml`` setting that packs ``LICENSE``.
"""

from __future__ import annotations

import io
import os
import subprocess  # ruff: ignore[suspicious-subprocess-import] runs the checked-in check
import sys
import tarfile
import tomllib
import typing as typ

from hypothesis import given, settings
from hypothesis import strategies as st

from tests.make_contract_helpers import repo_root, sole_workflow_step

if typ.TYPE_CHECKING:
    import collections.abc as cabc
    from pathlib import Path

    import pytest

WORKFLOW = ".github/workflows/build-wheels.yml"
JOB = "verify-wheel-install"
STEP = "Check source distribution members and release features"
ROOT = "femtologging-0.2.0b1"
REQUIRED_MEMBERS = (
    "README.md",
    "femtologging/__init__.py",
    "femtologging/_rust_compat.py",
    "rust_extension/Cargo.toml",
    "rust_extension/Cargo.lock",
    "rust_extension/src/lib.rs",
    "rust_extension/src/python_module.rs",
)
PYPROJECT = '[tool.maturin]\nfeatures = ["python"]\n'
PKG_INFO = "Metadata-Version: 2.4\nName: femtologging\nVersion: 0.2.0b1\n"
_LICENCE_PATHS = st.sampled_from(
    ("LICENSE", "COPYING", "licences/MIT.txt", "licences/vendor/Apache-2.0.txt"),
)


def _member_check_source() -> str:
    """Return the Python program embedded in the workflow step's heredoc."""
    script = str(sole_workflow_step(WORKFLOW, JOB, STEP)["run"])
    body = script.split("<<'PY'\n", 1)[1].rsplit("\nPY", 1)[0]
    return "\n".join(line.removeprefix("          ") for line in body.splitlines())


def _write_sdist(
    path: Path,
    *,
    declared: cabc.Iterable[str] = ("LICENSE",),
    packed: cabc.Iterable[str] = ("LICENSE",),
) -> None:
    """Write an sdist with independent declared and archived licence paths."""
    licence_headers = "".join(f"License-File: {name}\n" for name in sorted(declared))
    members = dict.fromkeys(REQUIRED_MEMBERS, b"")
    members["pyproject.toml"] = PYPROJECT.encode()
    members["PKG-INFO"] = (
        f"{PKG_INFO}{licence_headers}\nLicense-File: not-a-header.txt\n"
    ).encode()
    members.update(dict.fromkeys(sorted(packed), b"Licence text"))
    with tarfile.open(path, mode="w:gz") as archive:
        for name, data in members.items():
            info = tarfile.TarInfo(f"{ROOT}/{name}")
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))


def _run_member_check(sdist: Path) -> subprocess.CompletedProcess[str]:
    """Run the workflow's member check against ``sdist``."""
    # ruff: ignore[subprocess-without-shell-equals-true] the current interpreter
    # runs the workflow's own checked-in program.
    return subprocess.run(
        [sys.executable, "-c", _member_check_source()],
        capture_output=True,
        check=False,
        env={**os.environ, "SDIST_PATH": str(sdist)},
        text=True,
        timeout=30,
    )


def test_sdist_with_its_license_file_passes(tmp_path: Path) -> None:
    """An sdist that contains every declared License-File is accepted."""
    sdist = tmp_path / f"{ROOT}.tar.gz"
    _write_sdist(sdist)

    result = _run_member_check(sdist)

    assert result.returncode == 0, f"a complete sdist was rejected:\n{result.stderr}"


def test_sdist_missing_a_declared_license_file_fails(tmp_path: Path) -> None:
    """An sdist naming a License-File it lacks fails, as PyPI would reject it.

    Only the header is read: a ``License-File:`` line in the description body
    is not a declaration, so ``not-a-header.txt`` must not be reported.
    """
    sdist = tmp_path / f"{ROOT}.tar.gz"
    _write_sdist(sdist, packed=())

    result = _run_member_check(sdist)

    assert result.returncode != 0, "an sdist without its LICENSE was accepted"
    assert "License-File entries it does not contain: LICENSE\n" in result.stderr, (
        f"unexpected failure:\n{result.stderr}"
    )


@settings(max_examples=30, deadline=None)
@given(declared=st.sets(_LICENCE_PATHS), packed=st.sets(_LICENCE_PATHS))
def test_sdist_requires_every_declared_licence_path(
    tmp_path_factory: pytest.TempPathFactory,
    declared: set[str],
    packed: set[str],
) -> None:
    """The archive passes exactly when it contains all paths from the headers."""
    sdist = tmp_path_factory.mktemp("sdist-licence") / f"{ROOT}.tar.gz"
    _write_sdist(sdist, declared=declared, packed=packed)

    result = _run_member_check(sdist)

    assert (result.returncode == 0) == declared.issubset(packed), (
        f"declared {sorted(declared)}, packed {sorted(packed)}: {result.stderr}"
    )


def test_maturin_packs_license_into_the_sdist() -> None:
    """``pyproject.toml`` asks maturin to put LICENSE in the sdist."""
    pyproject = tomllib.loads((repo_root() / "pyproject.toml").read_text("utf-8"))
    include = pyproject["tool"]["maturin"]["include"]

    assert {"path": "LICENSE", "format": "sdist"} in include, (
        "the sdist must carry LICENSE, which its License-File metadata names"
    )
