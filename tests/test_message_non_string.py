"""Non-string, no-argument message tests.

Purpose
-------
A non-string message with no positional arguments is *text*, not a template:
it is converted once with ``str()`` and then clipped by the output budget. These
tests pin that path, which differs from an interpolated call: it is never
admitted against the template budget, never parsed, and never passed to an
interpolation operator.

Notes
-----
The message text here deliberately contains ``%`` and brace syntax so a
regression that treated the rendering as a template would fail loudly rather
than silently reformat it.

Examples
--------
>>> from tests.message_interpolation_support import make_logger
>>> logger = make_logger("nonstring.example")
>>> logger.info(42)
'nonstring.example [INFO] 42'

"""

from __future__ import annotations

import typing as typ

import pytest

from tests.message_interpolation_support import (
    MESSAGE_LIMIT_BYTES,
    make_logger,
    record_message,
)

if typ.TYPE_CHECKING:
    from femtologging import FemtoLogger


@pytest.fixture
def logger() -> FemtoLogger:
    """Return an enabled standalone logger for this suite.

    Returns
    -------
    FemtoLogger
        A standalone logger enabled for INFO and above.
    """
    return make_logger("message.contract")


def test_non_string_message_with_percent_syntax_stays_literal(
    logger: FemtoLogger,
) -> None:
    """A no-argument non-string message is text, not a template."""

    class Renders:
        """A non-string message that renders percent and brace syntax."""

        def __str__(self) -> str:
            """Return text that must stay literal."""
            return "100% ready; {braces} too"

    assert record_message(logger.info(Renders())) == "100% ready; {braces} too", (
        'record_message(logger.info(Renders())) == "100%... should hold'
    )


def test_oversized_non_string_message_is_truncated_not_failed(
    logger: FemtoLogger,
) -> None:
    """A no-argument non-string message clips rather than failing admission."""

    class Renders:
        """A non-string message that renders one byte over the limit."""

        def __str__(self) -> str:
            """Return an oversized rendering."""
            return "a" * (MESSAGE_LIMIT_BYTES + 1)

    errors_before = logger.get_message_format_errors()
    truncations_before = logger.get_message_truncations()
    message = record_message(logger.info(Renders()))
    assert message is not None, "a non-string message must still be emitted"
    assert message.endswith("..."), "the rendered text must be truncated"
    assert len(message.encode("utf-8")) == MESSAGE_LIMIT_BYTES, (
        'len(message.encode("utf-8")) == MESSAGE_LIMIT_B... should hold'
    )
    assert logger.get_message_format_errors() == errors_before, (
        "logger.get_message_format_errors() == errors_be... should hold"
    )
    assert logger.get_message_truncations() == truncations_before + 1, (
        "logger.get_message_truncations() == truncations... should hold"
    )
