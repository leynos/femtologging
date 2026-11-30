# ruff: file-ignore[assert] Test support helpers assert on their callers' behalf.
"""Shared fixtures and helpers for the message interpolation test suites.

Purpose
-------
The message-boundary suites all render through one standalone logger whose
default formatter prefixes ``name [LEVEL] ``. They all need the same record
message extracted from that rendering, the same fixed 64 KiB limit, and a
stdlib oracle for percent calls. Keeping those here means each test module
states only what it checks.

Notes
-----
The logger is standalone: it is not registered with the global manager and has
no handlers, so a call formats and returns without starting any I/O. That
keeps the suites independent of the manager and of handler timing.

Examples
--------
>>> from tests.message_interpolation_support import record_message
>>> record_message("message.contract [INFO] hello")
'hello'
>>> record_message(None) is None
True
"""

from __future__ import annotations

import logging

from femtologging import FemtoLogger

#: The fixed 64 KiB limit the message design specifies for template and output.
MESSAGE_LIMIT_BYTES = 65_536

#: The truncation marker appended to a clipped message.
TRUNCATION_MARKER = "..."

#: The logger name every suite renders through.
LOGGER_NAME = "message.contract"


def stdlib_oracle(message: object, args: tuple[object, ...]) -> str:
    """Return the stdlib's rendering of *message* with *args*.

    The oracle is ``logging.LogRecord(...).getMessage()``, which performs the
    same single-truthy-mapping normalization the production boundary must
    reproduce. Callers pass fresh, equivalent objects so the oracle never
    observes mutations the implementation caused.

    Parameters
    ----------
    message
        The message object, before conversion.
    args
        The positional arguments, as bound by the caller's variadic tuple.

    Returns
    -------
    str
        The stdlib's final message text.
    """
    record = logging.LogRecord(
        name="oracle",
        level=logging.INFO,
        pathname=__file__,
        lineno=1,
        msg=message,
        args=args,
        exc_info=None,
    )
    return record.getMessage()


def record_message(rendered: str | None, name: str = LOGGER_NAME) -> str | None:
    """Return the record message from a default-formatted rendering.

    The default formatter renders ``name [LEVEL] message``; tests assert the
    message, so the prefix is stripped explicitly rather than hidden behind a
    loose substring check.

    Parameters
    ----------
    rendered
        The value returned by a logging call, or ``None``.
    name
        The logger name whose ``[INFO]`` prefix the rendering carries.

    Returns
    -------
    str | None
        The text after the layout prefix, or ``None`` when nothing was emitted.
    """
    if rendered is None:
        return None
    prefix = f"{name} [INFO] "
    assert rendered.startswith(prefix), (
        f"expected the default layout prefix {prefix!r}; got {rendered!r}"
    )
    return rendered[len(prefix) :]


def make_logger(name: str) -> FemtoLogger:
    """Return a standalone logger named *name*, enabled for INFO and above.

    Each suite builds its own fixture from this factory so its doctest output
    and layout prefix name that suite's logger.

    Parameters
    ----------
    name
        The logger name used in the default rendering.

    Returns
    -------
    FemtoLogger
        A standalone logger, not registered with the global manager, with no
        handlers and a threshold of ``INFO``.
    """
    instance = FemtoLogger(name)
    instance.set_level("INFO")
    return instance
