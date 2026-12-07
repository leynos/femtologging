"""Snapshot and ownership tests for the public message boundary.

Purpose
-------
Record the deterministic public rendering of the boundary's principal outcomes
— literal, percent, brace, sentinel, truncation, and the counters each raises —
so a change to the marker, the layout, or the accounting shows up as a reviewable
diff. Also prove ownership: after a call returns, mutating the argument cannot
change the message that was already queued, and the argument is released rather
than retained by the record path.

Notes
-----
The snapshots hold short texts, never 64 KiB blobs; the truncation case asserts
the length arithmetic directly in addition to the snapshot, so the marker and
byte count are checked even if the snapshot were regenerated.

Examples
--------
>>> from tests.message_interpolation_support import make_logger
>>> logger = make_logger("snapshot.example")
>>> logger.info("literal")
'snapshot.example [INFO] literal'

"""

from __future__ import annotations

import logging
import typing as typ
import weakref

import pytest

from tests.message_interpolation_support import (
    MESSAGE_LIMIT_BYTES,
    make_logger,
    record_message,
)

if typ.TYPE_CHECKING:
    from pathlib import Path

    from syrupy.assertion import SnapshotAssertion

    from femtologging import FemtoLogger

SENTINEL = "<message formatting failed>"


@pytest.fixture
def logger() -> FemtoLogger:
    """Return an enabled standalone logger for the snapshot suite.

    Returns
    -------
    FemtoLogger
        A standalone logger enabled for INFO and above.
    """
    return make_logger("snapshot.example")


def test_literal_rendering_matches_snapshot(
    logger: FemtoLogger, snapshot: SnapshotAssertion
) -> None:
    """A literal message renders deterministically."""
    assert logger.info("literal message") == snapshot, "literal rendering differs"


def test_percent_rendering_matches_snapshot(
    logger: FemtoLogger, snapshot: SnapshotAssertion
) -> None:
    """Percent interpolation renders deterministically."""
    assert logger.info("user %s scored %d", "Ada", 3) == snapshot, (
        "percent rendering differs"
    )


def test_brace_rendering_matches_snapshot(
    logger: FemtoLogger, snapshot: SnapshotAssertion
) -> None:
    """Brace interpolation renders deterministically."""
    assert logger.info("user {} scored {}", "Ada", 3, message_style="{") == snapshot, (
        "brace rendering differs"
    )


def test_sentinel_rendering_matches_snapshot(
    logger: FemtoLogger, snapshot: SnapshotAssertion
) -> None:
    """A contained failure renders the fixed sentinel."""
    assert logger.info("%d", "not a number") == snapshot, "sentinel rendering differs"


def test_truncation_marker_matches_snapshot(
    logger: FemtoLogger, snapshot: SnapshotAssertion
) -> None:
    """Clipping produces the marker; the snapshot holds only the short tail.

    The message itself is 65,536 bytes, so the snapshot records the tail after
    the retained prefix rather than the whole blob. The marker and the exact
    length are asserted directly beside it.
    """
    message = record_message(
        logger.info("%s", "a" * (MESSAGE_LIMIT_BYTES + 1)),
        "snapshot.example",
    )
    assert message is not None, "a clipped message must still be emitted"
    assert message.endswith("..."), "the clipped message must end with the marker"
    assert len(message.encode("utf-8")) == MESSAGE_LIMIT_BYTES, (
        "the clipped message must exactly fill the output budget"
    )
    assert message[-10:] == snapshot, "truncation tail differs"


def test_counters_after_one_failure_and_one_truncation(
    logger: FemtoLogger, snapshot: SnapshotAssertion
) -> None:
    """The two counters each increment once per relevant outcome."""
    errors_before = logger.get_message_format_errors()
    truncations_before = logger.get_message_truncations()
    logger.info("%d", "not a number")
    logger.info("%s", "a" * (MESSAGE_LIMIT_BYTES + 1))
    delta = {
        "format_errors": logger.get_message_format_errors() - errors_before,
        "truncations": logger.get_message_truncations() - truncations_before,
    }
    assert delta == {"format_errors": 1, "truncations": 1}, (
        f"unexpected counter deltas: {delta!r}"
    )
    assert delta == snapshot, "counter deltas differ from the snapshot"


def test_argument_is_released_and_mutation_cannot_change_output(
    logger: FemtoLogger,
) -> None:
    """After the call returns, the argument is free and its later mutation is inert."""

    class Mutable:
        """A mutable argument whose text can change after the call."""

        def __init__(self, value: str) -> None:
            """Store the initial text."""
            self.value = value

        def __str__(self) -> str:
            """Return the current text, defaulting to an empty string."""
            return self.value or ""

    argument = Mutable("first")
    reference = weakref.ref(argument)
    rendered = logger.info("value %s", argument)
    assert record_message(rendered, "snapshot.example") == "value first", (
        "the argument was not rendered"
    )
    # Mutating after the call must not change the already-produced text.
    argument.value = "second"
    assert record_message(rendered, "snapshot.example") == "value first", (
        "mutation after return changed the emitted message"
    )
    del argument
    # The record path must not retain the argument once the call returns.
    assert reference() is None, "the record path retained the argument"


def test_queued_record_is_owned_and_unaffected_by_later_mutation(
    tmp_path: Path,
) -> None:
    """A record queued behind a blocked worker retains no Python objects.

    The worker is held inside an earlier record's ``emit``; the target record
    is then submitted and its argument mutated and deleted while the target
    still awaits processing. The weak reference must clear before the blocker
    is released, proving the target was materialized at call time, and the
    text eventually emitted must be the original.
    """
    import threading

    from femtologging import StdlibHandlerAdapter

    entered = threading.Event()
    release = threading.Event()

    class BlockingHandler(logging.Handler):
        """Block the worker on the first record until the test releases it."""

        def __init__(self) -> None:
            """Prepare the record slot and the one-shot block state."""
            super().__init__()
            self.messages: list[str] = []
            self.blocked = False

        def emit(self, record: logging.LogRecord) -> None:
            """Block once, then store each record's message."""
            if not self.blocked:
                self.blocked = True
                entered.set()
                if not release.wait(10.0):
                    message = "the test never released the blocking handler"
                    raise AssertionError(message)
            self.messages.append(record.getMessage())

    handler = BlockingHandler()
    logger = make_logger("owned.queued")
    # A plain `logging.Handler` exposes `emit`; the adapter turns the femto
    # record into a `LogRecord` and calls it on the worker.
    logger.add_handler(StdlibHandlerAdapter(handler))

    class Mutable:
        """A mutable argument whose text changes after the call."""

        def __init__(self) -> None:
            """Start with the original text."""
            self.value = "original"

        def __str__(self) -> str:
            """Return the current text, or an empty string when unset."""
            return self.value or ""

    try:
        # Block the worker on an earlier record so the target stays queued.
        logger.info("blocker")
        assert entered.wait(10.0), "the worker never entered the blocking handler"
        argument = Mutable()
        reference = weakref.ref(argument)
        logger.info("value %s", argument)
        # The target record still awaits processing: mutate and release the
        # argument, then check ownership *before* letting the worker continue.
        argument.value = "mutated"
        del argument
        assert reference() is None, "the queued record retained the argument"
    finally:
        # Always release the worker, so a failed assertion above cannot strand it.
        release.set()
    assert logger.flush_handlers(), "the queued records were not flushed"
    assert handler.messages == ["blocker", "value original"], (
        f"the queued records followed the mutation: {handler.messages!r}"
    )
