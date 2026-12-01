"""Re-enter message conversion from a temporary's finalizer.

Conversion creates a Python temporary — the ``str`` returned by ``__str__`` —
whose finalizer logs to a second logger. The temporary is released while the
conversion guard is still held, so the nested call must be counted and dropped
before any record is built. Without that guard the finalizer's log would
convert again and could recurse.

The marker is printed only after the outer call returns, so a deadlock fails
the harness.

Checks go through ``scenario_support.require`` rather than ``assert``, which
``python -O`` would remove.

Run by ``tests.reentrant_finalizer_support`` in a child interpreter.
"""

from __future__ import annotations

from femtologging import FemtoLogger
from tests.fixtures.scenario_support import require

OUTER_NAME = "guard.temporary.outer"
INNER_NAME = "guard.temporary.inner"
MARKER = "temporary-finalizer-complete"


class State:
    """Track what the finalizer and the loggers observed."""

    def __init__(self) -> None:
        """Start before any conversion."""
        self.inner: FemtoLogger | None = None
        self.finalizer_nested_result: object = "unset"
        self.finalizer_delta = 0
        self.finalized = False


STATE = State()


# The temporary must be a genuine ``str`` instance so conversion retains it;
# a ``UserString`` would be a different type the boundary never holds.
class FinalizingTemporary(str):  # ruff: ignore[subclass-builtin] must be a str instance
    """The converted template, whose finalizer logs on release."""

    def __del__(self) -> None:
        """Log through the inner logger while the conversion guard is held."""
        inner = STATE.inner
        if inner is None:  # pragma: no cover - the logger is always set up
            return
        before = inner.get_message_format_errors()
        STATE.finalizer_nested_result = inner.info("nested %s", "value")
        STATE.finalizer_delta = inner.get_message_format_errors() - before
        STATE.finalized = True


class FinalizingMessage:
    """A message whose conversion returns the finalizing temporary."""

    def __str__(self) -> str:
        """Return a fresh finalizing temporary."""
        return FinalizingTemporary("outer %s")


def main() -> None:
    """Run the scenario and print the completion marker."""
    outer = FemtoLogger(OUTER_NAME)
    outer.set_level("INFO")
    inner = FemtoLogger(INNER_NAME)
    inner.set_level("INFO")
    STATE.inner = inner

    rendered = outer.info(FinalizingMessage(), "message")

    require(
        rendered == f"{OUTER_NAME} [INFO] outer message",
        f"the outer conversion did not complete: {rendered!r}",
    )
    require(STATE.finalized, "the temporary was not finalised during the call")
    require(
        STATE.finalizer_nested_result is None,
        "the finalizer's nested call must return None, got "
        f"{STATE.finalizer_nested_result!r}",
    )
    require(
        STATE.finalizer_delta == 1,
        "the finalizer's nested call must count one error, counted "
        f"{STATE.finalizer_delta}",
    )
    # A later ordinary call proves the conversion guard reset.
    require(
        inner.info("after %s", "finalizer") is not None,
        "the conversion guard did not reset after the outer call",
    )
    print(MARKER)


if __name__ == "__main__":
    main()
