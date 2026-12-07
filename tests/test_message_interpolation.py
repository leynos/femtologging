"""Message interpolation tests for ``FemtoLogger``.

Purpose
-------
Pin the bounded caller-side message materialization contract: percent
positional and mapping interpolation, explicit brace interpolation, literal
no-argument strings, non-string message conversion, and the fixed limits that
guard template size and output size.

Notes
-----
Percent calls are compared with ``logging.LogRecord(...).getMessage()`` used
as a differential oracle through
:func:`tests.message_interpolation_support.stdlib_oracle`.
No-argument literal behaviour is tested against the design rather than the
stdlib oracle, because the design deliberately diverges there for string
subclasses.

Examples
--------
>>> from femtologging import FemtoLogger
>>> logger = FemtoLogger("message.contract")
>>> logger.set_level("INFO")
>>> logger.info("user %s logged in", "Ada")
'message.contract [INFO] user Ada logged in'
>>> logger.info("user {} logged in", "Ada", message_style="{")
'message.contract [INFO] user Ada logged in'

"""

from __future__ import annotations

import collections
import math
import typing as typ

import pytest

from tests.message_interpolation_support import (
    LOGGER_NAME,
    MESSAGE_LIMIT_BYTES,
    make_logger,
    record_message,
    stdlib_oracle,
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
    return make_logger(LOGGER_NAME)


@pytest.mark.parametrize(
    ("template", "args"),
    [
        pytest.param("user %s logged in", ("Ada",), id="single-percent-s"),
        pytest.param("%s + %s = %s", (1, 2, 3), id="multiple-percent-s"),
        pytest.param("value=%d", (42,), id="decimal"),
        pytest.param("ratio=%f", (1.5,), id="float"),
        pytest.param("padded=[%5d]", (42,), id="width"),
        pytest.param("rounded=%.2f", (math.pi,), id="precision"),
        pytest.param("repr=%r", ("quoted",), id="repr-conversion"),
        pytest.param("100% ready", (), id="literal-percent-no-args"),
        pytest.param("half %% done %s", ("now",), id="escaped-percent"),
        pytest.param("braces {stay} literal %s", ("here",), id="braces-stay-percent"),
    ],
)
def test_percent_calls_match_stdlibstdlib_oracle(
    logger: FemtoLogger, template: str, args: tuple[object, ...]
) -> None:
    """Percent interpolation must agree with the stdlib message oracle."""
    expected = stdlib_oracle(template, args)
    assert record_message(logger.info(template, *args)) == expected, (
        "record_message(logger.info(template, *args)) == expected should hold"
    )


def test_percent_mapping_operand(logger: FemtoLogger) -> None:
    """A single truthy mapping becomes the percent operand."""
    assert (
        record_message(
            logger.info("%(user)s scored %(score)d", {"user": "Ada", "score": 3})
        )
        == "Ada scored 3"
    ), 'record_message(logger.info("%(user)s scored %(score)d... should hold'
    assert record_message(logger.info("%(user)s", {"user": "Ada"})) == stdlib_oracle(
        "%(user)s", ({"user": "Ada"},)
    ), 'record_message(logger.info("%(user)s", {"user": "Ada"... should hold'


def test_percent_empty_mapping_stays_positional(logger: FemtoLogger) -> None:
    """A lone empty mapping is treated as a positional argument, not a mapping."""
    # The stdlib keeps the tuple when the single mapping is falsy, so "%s" sees
    # the mapping itself and renders it, producing "{}".
    expected = stdlib_oracle("%s", ({},))
    assert record_message(logger.info("%s", {})) == expected, (
        'record_message(logger.info("%s", {})) == expected should hold'
    )


def test_userstring_template_is_converted_once(logger: FemtoLogger) -> None:
    """A ``UserString`` message is converted once, then interpolated."""

    class Prefixed(collections.UserString):
        """A ``UserString`` whose ``__str__`` prefixes the underlying text."""

        def __str__(self) -> str:
            """Return the underlying text with a ``prefix `` in front."""
            return "prefix " + str(self.data)

    # ``UserString`` is not a ``str`` subclass, so this exercises the
    # non-string conversion path rather than a subclass ``__str__``. The
    # subclass case is covered by the dedicated native test, and the point here
    # is that conversion happens once and then normal interpolation applies.
    assert (
        record_message(logger.info(Prefixed("hello %s"), "world"))
        == "prefix hello world"
    ), 'record_message(logger.info(Prefixed("hello %s"), "wor... should hold'


def test_non_string_message_without_arguments_is_converted(
    logger: FemtoLogger,
) -> None:
    """A non-string, no-argument message is converted once via ``str()``."""

    class Rendered:
        """An object whose ``__str__`` yields a fixed message."""

        def __str__(self) -> str:
            """Return the fixed message text."""
            return "rendered object"

    assert record_message(logger.info(Rendered())) == "rendered object", (
        'record_message(logger.info(Rendered())) == "rendered ... should hold'
    )


def test_non_string_message_with_percent_arguments(logger: FemtoLogger) -> None:
    """A non-string message with arguments is converted then interpolated."""

    class Template:
        """An object whose ``__str__`` yields a percent template."""

        def __str__(self) -> str:
            """Return the percent template text."""
            return "value %s"

    assert record_message(logger.info(Template(), "here")) == "value here", (
        'record_message(logger.info(Template(), "here")) == "v... should hold'
    )


@pytest.mark.parametrize(
    ("template", "args", "expected"),
    [
        pytest.param(
            "user {} logged in", ("Ada",), "user Ada logged in", id="positional"
        ),
        pytest.param("{0}-{1}", ("a", "b"), "a-b", id="reordered-positional"),
        pytest.param(
            "{user} scored {score}",
            ({"user": "Ada", "score": 3},),
            "Ada scored 3",
            id="mapping-format-map",
        ),
        pytest.param(
            "{user}",
            ({"user": "Ada"},),
            "Ada",
            id="single-key-mapping",
        ),
        pytest.param("{{escaped}} {}", ("x",), "{escaped} x", id="escaped-braces"),
        pytest.param("{!r}", ("quoted",), "'quoted'", id="repr-conversion"),
        pytest.param("{:>5}", (7,), "    7", id="format-specification"),
        pytest.param(
            "literal %s braces {}",
            ("here",),
            "literal %s braces here",
            id="percent-stays-literal",
        ),
    ],
)
def test_brace_calls(
    logger: FemtoLogger,
    template: str,
    args: tuple[object, ...],
    expected: str,
) -> None:
    """Explicit brace interpolation follows Python's own ``str.format`` rules."""
    assert (
        record_message(logger.info(template, *args, message_style="{")) == expected
    ), "record_message(logger.info(template, *args, message_s... should hold"


def test_brace_empty_mapping_is_supported(logger: FemtoLogger) -> None:
    """An empty mapping is still a mapping for ``format_map``."""
    assert (
        record_message(logger.info("no fields here", message_style="{"))
        == "no fields here"
    ), 'record_message(logger.info("no fields here", message_... should hold'
    errors_before = logger.get_message_format_errors()
    assert record_message(logger.info("{missing}", {}, message_style="{")) == (
        "<message formatting failed>"
    ), "a missing mapping key must emit the failure sentinel"
    assert logger.get_message_format_errors() == errors_before + 1, (
        "a missing mapping key must count one formatting error"
    )


def test_brace_without_arguments_is_literal(logger: FemtoLogger) -> None:
    """A no-argument brace message keeps its braces as literal text."""
    assert (
        record_message(logger.info("plain {braces} %s", message_style="{"))
        == "plain {braces} %s"
    ), 'record_message(logger.info("plain {braces} %s", messa... should hold'


def test_literal_percent_without_arguments(logger: FemtoLogger) -> None:
    """A no-argument string containing percent signs stays literal."""
    assert (
        record_message(logger.info("100% ready; %s pending"))
        == "100% ready; %s pending"
    ), 'record_message(logger.info("100% ready; %s pending"))... should hold'


def test_percent_style_is_the_default(logger: FemtoLogger) -> None:
    """Omitting ``message_style`` selects percent interpolation."""
    assert record_message(logger.info("x=%s", 1)) == "x=1", (
        'record_message(logger.info("x=%s", 1)) == "x=1" should hold'
    )
    assert record_message(logger.info("%s", 1)) == stdlib_oracle("%s", (1,)), (
        'record_message(logger.info("%s", 1)) == stdlib_oracle("%s",... should hold'
    )


@pytest.mark.parametrize(
    ("alias", "level_tag"),
    [
        ("debug", "DEBUG"),
        ("info", "INFO"),
        ("warning", "WARN"),
        ("error", "ERROR"),
        ("critical", "CRITICAL"),
    ],
)
def test_every_level_method_accepts_arguments(
    logger: FemtoLogger, alias: str, level_tag: str
) -> None:
    """Every convenience method supports message arguments at its own level."""
    logger.set_level("TRACE")
    method = getattr(logger, alias)
    prefix = f"message.contract [{level_tag}] "
    for rendered, expected in (
        (method("value %s", 5), "value 5"),
        (method("value {}", 5, message_style="{"), "value 5"),
    ):
        assert rendered is not None, "rendered is not None should hold"
        assert rendered.startswith(prefix), rendered
        assert rendered[len(prefix) :] == expected, (
            "rendered[len(prefix) :] == expected should hold"
        )


def test_log_method_accepts_arguments(logger: FemtoLogger) -> None:
    """``log`` accepts the same message arguments as the level methods."""
    assert record_message(logger.log("INFO", "value %s", 5)) == "value 5", (
        'record_message(logger.log("INFO", "value %s", 5)) == ... should hold'
    )
    assert (
        record_message(logger.log("INFO", "value {}", 5, message_style="{"))
        == "value 5"
    ), 'record_message(logger.log("INFO", "value {}", 5, mess... should hold'


def _raise_boom() -> typ.NoReturn:
    """Raise a ``ValueError`` from a helper so the calling test can catch it."""
    message = "boom"
    raise ValueError(message)


def test_exception_wrapper_accepts_arguments(logger: FemtoLogger) -> None:
    """The ``exception`` wrapper forwards message arguments to the native path."""
    try:
        _raise_boom()
    except ValueError:
        # The point of this test is that the wrapper forwards message
        # arguments while an explicit falsy exc_info suppresses capture.
        rendered = logger.exception(  # ruff: ignore[exception-without-exc-info] deliberate falsy exc_info
            "failure: %s", "boom", exc_info=False
        )
    assert rendered is not None, "rendered is not None should hold"
    prefix = "message.contract [ERROR] "
    assert rendered.startswith(prefix), rendered
    assert rendered[len(prefix) :] == "failure: boom", (
        'rendered[len(prefix) :] == "failure: boom" should hold'
    )


def test_output_is_truncated_at_the_limit(logger: FemtoLogger) -> None:
    """An oversized interpolated result is clipped with the truncation marker."""
    message = record_message(logger.info("%s", "a" * (MESSAGE_LIMIT_BYTES + 10)))
    assert message is not None, "message is not None should hold"
    encoded = message.encode("utf-8")
    assert len(encoded) <= MESSAGE_LIMIT_BYTES, (
        "len(encoded) <= MESSAGE_LIMIT_BYTES should hold"
    )
    assert message.endswith("..."), 'message.endswith("...") should hold'
    assert len(encoded) == MESSAGE_LIMIT_BYTES, (
        "len(encoded) == MESSAGE_LIMIT_BYTES should hold"
    )


def test_exact_fit_is_not_truncated(logger: FemtoLogger) -> None:
    """A result exactly at the limit is retained in full with no marker."""
    payload = "a" * MESSAGE_LIMIT_BYTES
    assert record_message(logger.info("%s", payload)) == payload, (
        'record_message(logger.info("%s", payload)) == payload should hold'
    )


def test_oversized_template_fails_before_interpolation(logger: FemtoLogger) -> None:
    """A template over the template budget fails rather than being clipped."""
    oversized = "a" * (MESSAGE_LIMIT_BYTES + 1) + "%s"
    assert (
        record_message(logger.info(oversized, "x")) == "<message formatting failed>"
    ), 'record_message(logger.info(oversized, "x")) == "<mess... should hold'


def test_multibyte_prefix_is_respected(logger: FemtoLogger) -> None:
    """Truncation cuts on a scalar boundary, never inside a multibyte scalar."""
    # Three-byte scalars mean the 65,536-byte limit lands mid-scalar unless the
    # accumulator walks back to a boundary.
    message = record_message(logger.info("%s", "€" * 40_000))
    assert message is not None, "message is not None should hold"
    assert message.endswith("..."), 'message.endswith("...") should hold'
    payload = message[:-3]
    assert payload.encode("utf-8").decode("utf-8") == payload, (
        'payload.encode("utf-8").decode("utf-8") == payload should hold'
    )
    assert len(message.encode("utf-8")) <= MESSAGE_LIMIT_BYTES, (
        'len(message.encode("utf-8")) <= MESSAGE_LIMIT_B... should hold'
    )


def test_message_mapping_is_not_merged_into_extra(logger: FemtoLogger) -> None:
    """A message mapping supplies percent fields, never structured ``extra``."""
    assert (
        record_message(
            logger.info("%(field)s", {"field": "value"}, extra={"other": "kept"})
        )
        == "value"
    ), 'record_message(logger.info("%(field)s", {"field": "va... should hold'


def test_more_than_32_arguments_fails_without_visiting(logger: FemtoLogger) -> None:
    """33 positional arguments are refused before any argument converts."""
    conversions: list[str] = []

    class Recording:
        """An argument whose conversion records that it ran."""

        def __str__(self) -> str:
            """Record the conversion and return some text."""
            conversions.append("converted")
            return "converted"

    args: tuple[object, ...] = tuple(Recording() for _ in range(33))
    assert record_message(logger.info("%s", *args)) == "<message formatting failed>", (
        'record_message(logger.info("%s", *args)) == "<message... should hold'
    )
    assert not conversions, (
        "the argument-count guard must run before any argument converts"
    )
