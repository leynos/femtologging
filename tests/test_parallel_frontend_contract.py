"""Contract test: every Cargo ``rustflags`` source carries the parallel frontend.

Cargo selects exactly one ``rustflags`` source and never merges them, so the
Linux target table must repeat the ``-Zthreads=8`` flag that ``[build]``
carries. A table that forgot it would silently turn the frontend off on Linux.
"""

from __future__ import annotations

import tomllib
import typing as typ
from pathlib import Path

ROOT: typ.Final[Path] = Path(__file__).resolve().parents[1]
THREADS_FLAG: typ.Final[str] = "-Zthreads=8"
LINUX_TABLE: typ.Final[str] = 'cfg(target_os = "linux")'


def test_every_rustflags_source_carries_the_parallel_frontend() -> None:
    """``[build]`` and the Linux table each carry ``-Zthreads=8``."""
    config = tomllib.loads((ROOT / ".cargo" / "config.toml").read_text("utf-8"))
    sources = {
        "[build]": config.get("build", {}).get("rustflags", []),
        f"[target.'{LINUX_TABLE}']": config
        .get("target", {})
        .get(LINUX_TABLE, {})
        .get("rustflags", []),
    }
    missing = [name for name, flags in sources.items() if THREADS_FLAG not in flags]
    assert not missing, f"these rustflags sources lack {THREADS_FLAG}: {missing}"
