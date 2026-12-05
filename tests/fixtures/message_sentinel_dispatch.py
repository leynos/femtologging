"""Re-enter message conversion from a filter that receives the failure sentinel.

The outer call fails conversion and emits the fixed sentinel. A caller-thread
filter then logs a *converting* message on a second logger. Without the
sentinel-dispatch guard that nested call would convert inside the outer record's
synchronous pipeline, and a filter that logs a failing message again would
recurse until the stack gave out.

The nested call must be counted once and dropped before the inner logger's
filters run; the outer sentinel must still be delivered. The marker is printed
only after both calls return, so a deadlock fails the harness.

Checks go through ``scenario_support.require`` rather than ``assert``, which
``python -O`` would remove.

Run by ``tests.reentrant_finalizer_support`` in a child interpreter.
"""

from __future__ import annotations

import typing as typ

from femtologging import (
    ConfigBuilder,
    LoggerConfigBuilder,
    PythonCallbackFilterBuilder,
    get_logger,
    reset_manager,
)
from tests.fixtures.scenario_support import require

if typ.TYPE_CHECKING:
    import logging

OUTER_NAME = "guard.sentinel.outer"
INNER_NAME = "guard.sentinel.inner"
MARKER = "sentinel-dispatch-complete"


class State:
    """Track what the filters observed."""

    def __init__(self) -> None:
        """Start with nothing observed."""
        self.outer_messages: list[str] = []
        self.inner_filter_runs = 0
        self.nested_result: object = "unset"
        self.nested_delta = 0


STATE = State()


def outer_filter(record: logging.LogRecord) -> bool:
    """Log a converting message on the inner logger, then accept the record."""
    STATE.outer_messages.append(record.getMessage())
    inner = get_logger(INNER_NAME)
    before = inner.get_message_format_errors()
    STATE.nested_result = inner.info("nested %s", "value")
    STATE.nested_delta = inner.get_message_format_errors() - before
    return True


def inner_filter(_record: logging.LogRecord) -> bool:
    """Count invocations; a nested call must never reach this filter."""
    STATE.inner_filter_runs += 1
    return True


def main() -> None:
    """Run the scenario and print the completion marker."""
    reset_manager()
    (
        ConfigBuilder()
        .with_filter("outer", PythonCallbackFilterBuilder(outer_filter))
        .with_filter("inner", PythonCallbackFilterBuilder(inner_filter))
        .with_logger(
            OUTER_NAME,
            LoggerConfigBuilder().with_level("INFO").with_filters(["outer"]),
        )
        .with_logger(
            INNER_NAME,
            LoggerConfigBuilder().with_level("INFO").with_filters(["inner"]),
        )
        .with_root_logger(LoggerConfigBuilder().with_level("INFO"))
        .build_and_init()
    )

    outer = get_logger(OUTER_NAME)
    rendered = outer.info("%d", "not a number")

    require(
        rendered is not None,
        f"the sentinel record must still be delivered, got {rendered!r}",
    )
    require(
        STATE.outer_messages == ["<message formatting failed>"],
        f"the filter should see exactly the sentinel, saw {STATE.outer_messages!r}",
    )
    require(
        STATE.nested_result is None,
        f"the nested call must return None, got {STATE.nested_result!r}",
    )
    require(
        STATE.nested_delta == 1,
        f"the nested call must count one error, counted {STATE.nested_delta}",
    )
    require(
        STATE.inner_filter_runs == 0,
        "the nested sentinel reached the inner filter "
        f"{STATE.inner_filter_runs} time(s)",
    )
    # A later ordinary call proves the sentinel guard reset.
    require(
        get_logger(INNER_NAME).info("after %s", "reentry") is not None,
        "the sentinel guard did not reset after the pipeline returned",
    )
    print(MARKER)


if __name__ == "__main__":
    main()
