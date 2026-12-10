"""Behavioural tests for Python callback filter failure warnings.

The Rust ``log`` facade accepts one global logger, so each probe runs in a
fresh interpreter where ``setup_rust_logging()`` can install its stderr
adapter without disturbing the test process's logging state.
"""

from __future__ import annotations

import subprocess  # ruff: ignore[suspicious-subprocess-import] a fresh interpreter isolates install-once global logger state
import sys


def test_python_callback_failure_warning_reports_the_drop_count() -> None:
    """A callback failure warning names the pending dropped-record count.

    This automates the manual check recorded in the pull request: one record
    reaches a raising callback filter, so the rate-limited warning must report
    exactly the one dropped record.
    """
    script = """
import femtologging
from femtologging import (
    ConfigBuilder,
    LoggerConfigBuilder,
    PythonCallbackFilterBuilder,
    get_logger,
)

femtologging.setup_rust_logging()


def boom(record):
    raise RuntimeError("boom")


(
    ConfigBuilder()
    .with_filter("boom", PythonCallbackFilterBuilder(boom))
    .with_logger("app", LoggerConfigBuilder().with_filters(["boom"]))
    .with_root_logger(LoggerConfigBuilder())
    .build_and_init()
)
get_logger("app").info("hello")
"""
    result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] fixed interpreter path and inline script
        [sys.executable, "-c", script],
        check=False,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, (
        "the fresh-process warning probe failed: "
        f"rc={result.returncode}, stdout={result.stdout!r}, "
        f"stderr={result.stderr!r}"
    )
    assert "Python filter callback failed; records dropped: 1" in result.stderr, (
        "a callback failure must warn with the pending drop count; "
        f"stderr={result.stderr!r}"
    )
