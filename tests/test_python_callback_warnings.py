"""Behavioural tests for Python callback filter failure warnings.

The Rust ``log`` facade accepts one global logger, so each probe runs in a
fresh interpreter where ``setup_rust_logging()`` can install its stderr
adapter without disturbing the test process's logging state.
"""

from __future__ import annotations

import subprocess  # ruff: ignore[suspicious-subprocess-import] a fresh interpreter isolates install-once global logger state
import sys

#: The warning a kept-pending failure produces on the next permitted report.
KEPT_PENDING_WARNING = "Python filter callback failed; records dropped: 2"

#: A probe whose stderr re-enters the failing filter from inside the warning.
#:
#: ``warn!`` writes synchronously to stderr, so the first line of every warning
#: runs while the callback-failure recursion guard is held. A stderr that logs
#: to the same filtered logger therefore turns that nested record into a
#: failure the guard must refuse. The refused failure must stay pending and be
#: reported by the next permitted warning instead of being taken and dropped.
REFUSED_WARNING_PROBE = """
import sys
import time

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


class RecursingStderr:
    def __init__(self, out):
        self.out = out
        self.recursed = False

    def write(self, text):
        if not self.recursed:
            self.recursed = True
            get_logger("app").info("nested")
        return self.out.write(text)

    def flush(self):
        return self.out.flush()


(
    ConfigBuilder()
    .with_filter("boom", PythonCallbackFilterBuilder(boom))
    .with_logger("app", LoggerConfigBuilder().with_filters(["boom"]))
    .with_root_logger(LoggerConfigBuilder())
    .build_and_init()
)

sys.stderr = RecursingStderr(sys.stderr)
get_logger("app").info("hello")
time.sleep(5.3)
get_logger("app").info("again")
time.sleep(0.3)
sys.stderr = sys.__stderr__
"""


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


def test_a_warning_refused_by_the_recursion_guard_keeps_its_count() -> None:
    """A refused failure warning leaves its count pending for the next report.

    The probe's stderr re-enters the failing filter while the first warning is
    still on the stack, so the guard refuses the nested report. Its failure
    must be reported by the next permitted warning, which this test observes
    as the higher count rather than as a silently discarded drop.
    """
    result = subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] fixed interpreter path and inline script
        [sys.executable, "-c", REFUSED_WARNING_PROBE],
        check=False,
        capture_output=True,
        text=True,
        timeout=30,
    )
    assert result.returncode == 0, (
        "the refused-warning probe failed: "
        f"rc={result.returncode}, stdout={result.stdout!r}, "
        f"stderr={result.stderr!r}"
    )
    assert "Python filter callback failed; records dropped: 1" in result.stderr, (
        f"the first warning must still report its own failure; stderr={result.stderr!r}"
    )
    assert KEPT_PENDING_WARNING in result.stderr, (
        "the refused failure must stay pending and be reported next; "
        f"stderr={result.stderr!r}"
    )
