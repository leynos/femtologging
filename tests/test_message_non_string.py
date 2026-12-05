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


def test_string_subclass_percent_override_matches_the_stdlib(
    logger: FemtoLogger,
) -> None:
    """A subclass returned by ``__str__`` keeps its ``__mod__`` override.

    The stdlib stores ``str(self.msg)`` and then applies ``%``, so a subclass
    with an overridden ``__mod__`` determines the result. The boundary must do
    the same rather than stripping the subclass before interpolation.
    """
    import logging

    # The subclass must be a genuine ``str`` so ``str(message)`` returns it;
    # a ``UserString`` is a different type and would not exercise the override.
    class Overriding(str):  # ruff: ignore[subclass-builtin] must be a str subclass
        """A string subclass whose percent operation returns fixed text."""

        def __mod__(self, _operand: object) -> str:
            """Return the override's text instead of formatting."""
            return "overridden"

    class Message:
        """A message whose conversion returns an overriding subclass."""

        def __str__(self) -> str:
            """Return the overriding subclass as the template."""
            return Overriding("value %s")

    oracle = logging.LogRecord(
        name="oracle",
        level=logging.INFO,
        pathname=__file__,
        lineno=1,
        msg=Message(),
        args=("ignored",),
        exc_info=None,
    ).getMessage()
    assert oracle == "overridden", "the oracle did not exercise the override"
    assert record_message(logger.info(Message(), "ignored")) == oracle, (
        'record_message(logger.info(Message(), "ignored"... should hold'
    )


def test_lying_subclass_len_cannot_skip_template_admission(logger: FemtoLogger) -> None:
    """A subclass that reports length zero cannot smuggle an oversized template.

    Code-point length must read the string's storage, not call an overridden
    ``__len__``; otherwise admission would skip the contents and the bounded
    read would emit nothing.
    """

    # Must be a genuine ``str`` so ``str(message)`` returns it unchanged; a
    # ``UserString`` would not exercise the storage-based length read.
    class LyingLength(str):  # ruff: ignore[subclass-builtin] must be a str subclass
        """Report zero length while holding real text."""

        def __len__(self) -> int:
            """Report zero regardless of the real length."""
            return 0

    class Message:
        """Convert to a subclass that lies about its length."""

        def __str__(self) -> str:
            """Render an oversized template with one conversion."""
            # A conversion keeps the operator valid, so the only difference from
            # a correct implementation is whether admission and extraction see
            # the real code-point length.
            return LyingLength("x" * (MESSAGE_LIMIT_BYTES + 1) + " %s")

    errors_before = logger.get_message_format_errors()
    rendered = record_message(logger.info(Message(), "unused"))
    assert rendered == "<message formatting failed>", (
        f"an oversized template must fail admission, got {rendered!r}"
    )
    assert logger.get_message_format_errors() == errors_before + 1, (
        "logger.get_message_format_errors() == errors_be... should hold"
    )


def test_raising_subclass_len_is_contained(logger: FemtoLogger) -> None:
    """A subclass whose ``__len__`` raises does not break bounded extraction."""

    # Must be a genuine ``str`` so it reaches the boundary's length read.
    class RaisingLength(str):  # ruff: ignore[subclass-builtin] must be a str subclass
        """Raise when asked for a length."""

        def __len__(self) -> int:
            """Fail if the boundary asks this object for its length."""
            message = "length must not be requested"
            raise RuntimeError(message)

    class Message:
        """Convert to a subclass whose length raises."""

        def __str__(self) -> str:
            """Render plain text as a length-raising subclass."""
            return RaisingLength("plain text")

    rendered = record_message(logger.info(Message()))
    assert rendered == "plain text", (
        f"the record's text should be read from storage, got {rendered!r}"
    )
