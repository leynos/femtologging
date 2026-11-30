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
as a differential oracle. The oracle receives freshly constructed, equivalent
objects so side effects during the implementation run cannot change what the
oracle sees. No-argument literal behaviour is tested against the design rather
than the stdlib oracle, because the design deliberately diverges there for
string subclasses.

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

import logging
import typing as typ

import pytest

from femtologging import FemtoLogger

if typ.TYPE_CHECKING:
    import collections.abc as cabc

#: The fixed 64 KiB output limit the design specifies.
MESSAGE_LIMIT_BYTES = 65_536


def _oracle(message: object, args: tuple[object, ...]) -> str:
    """Return the stdlib's rendering of *message* with *args*.

    The oracle is ``logging.LogRecord(...).getMessage()``, which performs the
    same single-truthy-mapping normalization the production boundary must
    reproduce. Callers pass fresh, equivalent objects so the oracle never
    observes mutations the implementation caused.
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


@pytest.fixture
def logger() -> FemtoLogger:
    """Return an enabled standalone logger that emits INFO and above.

    The logger is not registered with the global manager and has no handlers,
    so a call returns the formatted text without starting any I/O.
    """
    instance = FemtoLogger("message.contract")
    instance.set_level("INFO")
    return instance


#: The default formatter renders ``name [LEVEL] message``. Tests assert the
#: record message, so the layout prefix is stripped explicitly rather than
#: hidden behind a loose substring check.
_LAYOUT_PREFIX = ("message.contract", "INFO")


def _message(rendered: str | None) -> str | None:
    """Return the record message from a default-formatted rendering."""
    if rendered is None:
        return None
    name, level = _LAYOUT_PREFIX
    prefix = f"{name} [{level}] "
    assert rendered.startswith(prefix), (
        f"expected the default layout prefix {prefix!r}; got {rendered!r}"
    )
    return rendered[len(prefix) :]


@pytest.mark.parametrize(
    ("template", "args"),
    [
        pytest.param("user %s logged in", ("Ada",), id="single-percent-s"),
        pytest.param("%s + %s = %s", (1, 2, 3), id="multiple-percent-s"),
        pytest.param("value=%d", (42,), id="decimal"),
        pytest.param("ratio=%f", (1.5,), id="float"),
        pytest.param("padded=[%5d]", (42,), id="width"),
        pytest.param("rounded=%.2f", (3.14159,), id="precision"),
        pytest.param("repr=%r", ("quoted",), id="repr-conversion"),
        pytest.param("100% ready", (), id="literal-percent-no-args"),
        pytest.param("half %% done %s", ("now",), id="escaped-percent"),
        pytest.param("braces {stay} literal %s", ("here",), id="braces-stay-percent"),
    ],
)
def test_percent_calls_match_stdlib_oracle(
    logger: FemtoLogger, template: str, args: tuple[object, ...]
) -> None:
    """Percent interpolation must agree with the stdlib message oracle."""
    expected = _oracle(template, args)
    assert _message(logger.info(template, *args)) == expected


def test_percent_mapping_operand(logger: FemtoLogger) -> None:
    """A single truthy mapping becomes the percent operand."""
    assert (
        _message(logger.info("%(user)s scored %(score)d", {"user": "Ada", "score": 3}))
        == "Ada scored 3"
    )
    assert _message(logger.info("%(user)s", {"user": "Ada"})) == _oracle(
        "%(user)s", ({"user": "Ada"},)
    )


def test_percent_empty_mapping_stays_positional(logger: FemtoLogger) -> None:
    """A lone empty mapping is treated as a positional argument, not a mapping."""
    # The stdlib keeps the tuple when the single mapping is falsy, so "%s" sees
    # the mapping itself and renders it, producing "{}".
    expected = _oracle("%s", ({},))
    assert _message(logger.info("%s", {})) == expected


def test_percent_string_subclass_template_uses_its_str(logger: FemtoLogger) -> None:
    """A string subclass with arguments converts through its ``__str__``."""

    class Prefixed(str):
        def __str__(self) -> str:
            return "prefix " + str.__str__(self)

    assert _message(logger.info(Prefixed("hello %s"), "world")) == "prefix hello world"


def test_non_string_message_without_arguments_is_converted(
    logger: FemtoLogger,
) -> None:
    """A non-string, no-argument message is converted once via ``str()``."""

    class Rendered:
        def __str__(self) -> str:
            return "rendered object"

    assert _message(logger.info(Rendered())) == "rendered object"


def test_non_string_message_with_percent_arguments(logger: FemtoLogger) -> None:
    """A non-string message with arguments is converted then interpolated."""

    class Template:
        def __str__(self) -> str:
            return "value %s"

    assert _message(logger.info(Template(), "here")) == "value here"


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
    assert _message(logger.info(template, *args, message_style="{")) == expected


def test_brace_empty_mapping_is_supported(logger: FemtoLogger) -> None:
    """An empty mapping is still a mapping for ``format_map``."""
    assert (
        _message(logger.info("no fields here", message_style="{")) == "no fields here"
    )
    assert _message(logger.info("{missing}", {}, message_style="{")) != "{missing}"


def test_brace_without_arguments_is_literal(logger: FemtoLogger) -> None:
    """A no-argument brace message keeps its braces as literal text."""
    assert (
        _message(logger.info("plain {braces} %s", message_style="{"))
        == "plain {braces} %s"
    )


def test_literal_percent_without_arguments(logger: FemtoLogger) -> None:
    """A no-argument string containing percent signs stays literal."""
    assert _message(logger.info("100% ready; %s pending")) == "100% ready; %s pending"


def test_percent_style_is_the_default(logger: FemtoLogger) -> None:
    """Omitting ``message_style`` selects percent interpolation."""
    assert _message(logger.info("x=%s", 1)) == "x=1"
    assert _message(logger.info("%s", 1)) == _oracle("%s", (1,))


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
        assert rendered is not None
        assert rendered.startswith(prefix), rendered
        assert rendered[len(prefix) :] == expected


def test_log_method_accepts_arguments(logger: FemtoLogger) -> None:
    """``log`` accepts the same message arguments as the level methods."""
    assert _message(logger.log("INFO", "value %s", 5)) == "value 5"
    assert _message(logger.log("INFO", "value {}", 5, message_style="{")) == "value 5"


def test_exception_wrapper_accepts_arguments(logger: FemtoLogger) -> None:
    """The ``exception`` wrapper forwards message arguments to the native path."""
    try:
        raise ValueError("boom")
    except ValueError:
        rendered = logger.exception("failure: %s", "boom", exc_info=False)
    assert rendered is not None
    prefix = "message.contract [ERROR] "
    assert rendered.startswith(prefix), rendered
    assert rendered[len(prefix) :] == "failure: boom"


def test_output_is_truncated_at_the_limit(logger: FemtoLogger) -> None:
    """An oversized interpolated result is clipped with the truncation marker."""
    message = _message(logger.info("%s", "a" * (MESSAGE_LIMIT_BYTES + 10)))
    assert message is not None
    encoded = message.encode("utf-8")
    assert len(encoded) <= MESSAGE_LIMIT_BYTES
    assert message.endswith("...")
    assert len(encoded) == MESSAGE_LIMIT_BYTES


def test_exact_fit_is_not_truncated(logger: FemtoLogger) -> None:
    """A result exactly at the limit is retained in full with no marker."""
    payload = "a" * MESSAGE_LIMIT_BYTES
    assert _message(logger.info("%s", payload)) == payload


def test_oversized_template_fails_before_interpolation(logger: FemtoLogger) -> None:
    """A template over the template budget fails rather than being clipped."""
    oversized = "a" * (MESSAGE_LIMIT_BYTES + 1) + "%s"
    assert _message(logger.info(oversized, "x")) == "<message formatting failed>"


def test_multibyte_prefix_is_respected(logger: FemtoLogger) -> None:
    """Truncation cuts on a scalar boundary, never inside a multibyte scalar."""
    # Three-byte scalars mean the 65,536-byte limit lands mid-scalar unless the
    # accumulator walks back to a boundary.
    message = _message(logger.info("%s", "€" * 40_000))
    assert message is not None
    assert message.endswith("...")
    payload = message[:-3]
    assert payload.encode("utf-8").decode("utf-8") == payload
    assert len(message.encode("utf-8")) <= MESSAGE_LIMIT_BYTES


def test_message_mapping_is_not_merged_into_extra(logger: FemtoLogger) -> None:
    """A message mapping supplies percent fields, never structured ``extra``."""
    assert (
        _message(logger.info("%(field)s", {"field": "value"}, extra={"other": "kept"}))
        == "value"
    )


def test_more_than_32_arguments_fails_without_visiting(logger: FemtoLogger) -> None:
    """33 positional arguments yield the sentinel before any argument is read."""

    class Explodes:
        def __str__(self) -> str:  # pragma: no cover - must never run
            raise AssertionError("argument conversion must not run")

    args: tuple[object, ...] = tuple(Explodes() for _ in range(33))
    assert _message(logger.info("%s", *args)) == "<message formatting failed>"
