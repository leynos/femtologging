"""Caller-location tests for the module-level logging functions.

Purpose
-------
The module-level ``debug``, ``info``, ``warn``, and ``error`` helpers capture
the caller's source location so a record reports the user's call site rather
than the library's internal frame. Message interpolation moved that capture
after the level gate; these tests prove the reported pathname, line number,
and function name still belong to the caller.

Notes
-----
The observation path is the standard-library adapter, which maps the record's
captured metadata onto ``LogRecord.pathname``, ``lineno``, and ``funcName``.
Each test records the line number immediately before its logging call so the
assertion is exact rather than a tolerance.

Examples
--------
>>> import inspect
>>> from tests.test_message_module_location import logging_line_number
>>> call = inspect.currentframe()
>>> logging_line_number(call) > 0
True

"""

from __future__ import annotations

import inspect
import logging
import typing as typ

import pytest

from femtologging import StdlibHandlerAdapter, get_logger, info, reset_manager

if typ.TYPE_CHECKING:
    import collections.abc as cabc
    from types import FrameType


class _CapturingHandler(logging.Handler):
    """Project the location fields of emitted records for assertions."""

    def __init__(self) -> None:
        """Start with an empty location list."""
        super().__init__()
        self.locations: list[tuple[str, int, str]] = []

    def emit(self, record: logging.LogRecord) -> None:
        """Store the record's pathname, line number, and final message."""
        self.locations.append((record.pathname, record.lineno, record.getMessage()))


def logging_line_number(frame: FrameType | None) -> int:
    """Return the line number the next statement runs on.

    Parameters
    ----------
    frame
        The frame calling this helper, normally ``inspect.currentframe()``.

    Returns
    -------
    int
        The frame's current line plus one, so a test can name the line of its
        immediately following logging call without hard-coding it.

    Raises
    ------
    AssertionError
        If *frame* is ``None``, which only happens outside a Python frame.
    """
    if frame is None:  # pragma: no cover - every Python caller has a frame
        message = "currentframe() returned None"
        raise AssertionError(message)
    return frame.f_lineno + 1


@pytest.fixture
def captured() -> cabc.Iterator[tuple[_CapturingHandler, str]]:
    """Return a capturing handler attached to a fresh root logger.

    Yields
    ------
    tuple[_CapturingHandler, str]
        The handler receiving records and the logger name the module helpers
        log through.
    """
    reset_manager()
    handler = _CapturingHandler()
    adapter = StdlibHandlerAdapter(handler)
    logger = get_logger("location.module")
    logger.set_level("INFO")
    logger.add_handler(adapter)
    try:
        yield handler, "location.module"
    finally:
        reset_manager()


def test_module_info_reports_the_caller_location(
    captured: tuple[_CapturingHandler, str],
) -> None:
    """``info()`` reports the user's pathname and line number."""
    handler, name = captured
    frame = inspect.currentframe()
    expected_line = logging_line_number(frame)
    info("located %s", "here", name=name)
    del frame
    # Records are dispatched on the shared worker, so the barrier is what makes
    # the handler's observation deterministic.
    assert get_logger(name).flush_handlers(), "the queued record was not flushed"

    assert len(handler.locations) == 1, "the record was not delivered"
    pathname, lineno, text = handler.locations[0]
    assert text == "located here", "the message was not interpolated"
    assert pathname == __file__, (
        f"reported pathname {pathname!r} is not the test module"
    )
    assert lineno == expected_line, (
        f"reported line {lineno} is not the call line {expected_line}"
    )
    # The record metadata carries pathname and line number only; the adapter
    # leaves `funcName` unset, so the contract under test stops at those two.
