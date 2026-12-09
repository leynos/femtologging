"""Re-enter message conversion from inside a message's ``__str__``.

The outer call converts a message whose ``__str__`` logs to a *second* logger.
Without the caller-thread conversion guard, that nested call would convert a
message of its own, which would call back into this object and recurse until the
stack gave out. The guard makes the nested call counted and dropped before any
record is built, so the outer conversion completes.

The completion marker is printed only after the outer call returns, so a
deadlock fails the harness rather than looking like success.

Checks go through ``scenario_support.require`` rather than ``assert``, which
``python -O`` would remove.

Run by ``tests.reentrant_finalizer_support`` in a child interpreter.
"""

from __future__ import annotations

from femtologging import FemtoLogger
from tests.fixtures.scenario_support import require

OUTER_NAME = "message.reentry.outer"
INNER_NAME = "message.reentry.inner"


class State:
    """Track the phases reached during the scenario."""

    def __init__(self) -> None:
        """Start before any conversion."""
        self.inner: FemtoLogger | None = None
        self.inner_result: object = "unset"
        self.error_delta = 0


STATE = State()


class ReentrantMessage:
    """A message whose ``__str__`` logs to another logger."""

    def __str__(self) -> str:
        """Log through the inner logger while this conversion is active."""
        inner = STATE.inner
        if inner is None:
            message = "the inner logger was not set up"
            raise RuntimeError(message)
        before = inner.get_message_format_errors()
        STATE.inner_result = inner.info("nested %s", "value")
        STATE.error_delta = inner.get_message_format_errors() - before
        return "outer message"


def main() -> None:
    """Run the scenario and print the completion marker."""
    outer = FemtoLogger(OUTER_NAME)
    outer.set_level("INFO")
    inner = FemtoLogger(INNER_NAME)
    inner.set_level("INFO")
    STATE.inner = inner

    rendered = outer.info(ReentrantMessage())

    expected = f"{OUTER_NAME} [INFO] outer message"
    require(
        rendered == expected,
        f"outer conversion did not complete: {rendered!r}, expected {expected!r}",
    )
    require(
        STATE.inner_result is None,
        f"the nested call must return None, got {STATE.inner_result!r}",
    )
    require(
        STATE.error_delta == 1,
        f"the nested call must count one error, counted {STATE.error_delta}",
    )
    # A later ordinary call on the inner logger proves the guard reset.
    expected_after = f"{INNER_NAME} [INFO] after reentry"
    require(
        inner.info("after %s", "reentry") == expected_after,
        "the conversion guard did not reset after the outer call",
    )
    print("message-reentry-complete")


if __name__ == "__main__":
    main()
