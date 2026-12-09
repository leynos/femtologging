"""BDD steps for the Python message interpolation feature.

The scenarios drive the public API only: a real logger with a temporary file
handler, real drain and flush, and a real read-back of the emitted text. They
therefore establish observable behaviour rather than internal bookkeeping.

Examples
--------
The steps are exercised through :mod:`tests.features.message_interpolation`
and need no doctest of their own.
"""

from __future__ import annotations

import dataclasses
from pathlib import Path

import pytest
from pytest_bdd import given, parsers, scenarios, then, when

from femtologging import (
    ConfigBuilder,
    FemtoLogger,
    FileHandlerBuilder,
    LoggerConfigBuilder,
    get_logger,
    reset_manager,
)

FEATURES = Path(__file__).resolve().parents[1] / "features"

scenarios(str(FEATURES / "message_interpolation.feature"))

MESSAGE_LIMIT_BYTES = 65_536
MARKER = "..."


@dataclasses.dataclass(slots=True)
class InterpolationContext:
    """State shared across the steps of one scenario."""

    logger_name: str = "message.bdd"
    path: Path | None = None
    rendered: str | None = None
    hooks: list[str] = dataclasses.field(default_factory=list)
    errors_before: int = 0
    truncations_before: int = 0
    handler_logger: FemtoLogger | None = None


@pytest.fixture
def interpolation_ctx() -> InterpolationContext:
    """Return a fresh scenario context and reset the manager."""
    reset_manager()
    return InterpolationContext()


def _read_output(ctx: InterpolationContext) -> str:
    """Return the file's contents, or an empty string when it is absent."""
    if ctx.path is None or not ctx.path.exists():
        return ""
    return ctx.path.read_text()


def _install_file_handler(
    ctx: InterpolationContext, tmp_path: Path, level: str
) -> None:
    """Configure *level* logger ``message.bdd`` with a flushing file handler."""
    ctx.path = tmp_path / "message.log"
    builder = FileHandlerBuilder(str(ctx.path)).with_flush_after_records(1)
    config = ConfigBuilder().with_handler("file", builder)
    config = config.with_root_logger(LoggerConfigBuilder().with_level("WARN"))
    config = config.with_logger(
        ctx.logger_name,
        LoggerConfigBuilder().with_level(level).with_handlers(["file"]),
    )
    config.build_and_init()
    # ``get_logger`` returns the logger the configuration just built, so the
    # level and handlers set above are the ones the scenario exercises.
    ctx.handler_logger = get_logger(ctx.logger_name)
    ctx.errors_before = ctx.handler_logger.get_message_format_errors()
    ctx.truncations_before = ctx.handler_logger.get_message_truncations()


def _drain(ctx: InterpolationContext) -> None:
    """Flush the handler and wait for the record to reach the file."""
    builder = ctx.handler_logger
    assert builder is not None, "builder is not None should hold"
    builder.flush_handlers()


@given(
    "an enabled logger with a temporary file handler",
    target_fixture="interpolation_ctx",
)
def given_enabled_logger(
    interpolation_ctx: InterpolationContext, tmp_path: Path
) -> InterpolationContext:
    """Install an INFO-enabled logger writing to a temporary file."""
    _install_file_handler(interpolation_ctx, tmp_path, "INFO")
    return interpolation_ctx


@given(
    "a logger below its configured threshold",
    target_fixture="interpolation_ctx",
)
def given_disabled_logger(
    interpolation_ctx: InterpolationContext,
) -> InterpolationContext:
    """Install a logger whose threshold rejects DEBUG and leaves it standalone."""
    logger = FemtoLogger("message.bdd.disabled")
    logger.set_level("ERROR")
    interpolation_ctx.handler_logger = logger
    return interpolation_ctx


class _Probe:
    """Record hook invocations so a step can assert none ran."""

    def __init__(self, hooks: list[str]) -> None:
        """Bind the probe to *hooks*."""
        self._hooks = hooks

    def __str__(self) -> str:
        """Record ``str`` and fail if it is ever called."""
        self._hooks.append("str")
        message = "__str__ must not run for a disabled call"
        raise AssertionError(message)


@when(parsers.parse('the caller logs "{template}" with argument "{value}"'))
def when_logs_percent(
    interpolation_ctx: InterpolationContext, template: str, value: str
) -> None:
    """Log a percent message with one argument through the real logger."""
    logger = interpolation_ctx.handler_logger
    assert logger is not None, "logger is not None should hold"
    interpolation_ctx.rendered = logger.info(template, value)


BRACE_MAPPING_STEP = (
    'the caller logs "{template}" with mapping '
    '{{"user": "Ada", "score": 3}} in brace style'
)


@when(parsers.parse(BRACE_MAPPING_STEP))
def when_logs_brace_mapping(
    interpolation_ctx: InterpolationContext, template: str
) -> None:
    """Log a brace message with a mapping operand through the real logger."""
    logger = interpolation_ctx.handler_logger
    assert logger is not None, "logger is not None should hold"
    interpolation_ctx.rendered = logger.info(
        template, {"user": "Ada", "score": 3}, message_style="{"
    )


@when("the caller submits a message with a raising conversion hook")
def when_submits_raising(interpolation_ctx: InterpolationContext) -> None:
    """Submit a message whose ``__str__`` records and raises."""
    logger = interpolation_ctx.handler_logger
    assert logger is not None, "logger is not None should hold"
    probe = _Probe(interpolation_ctx.hooks)
    # DEBUG is below the ERROR threshold, so the call is rejected before any
    # conversion and the probe is never stringified.
    interpolation_ctx.rendered = logger.debug(probe)
    interpolation_ctx.rendered = logger.debug("%s", probe)


@when("a message conversion raises an ordinary exception")
def when_conversion_raises(interpolation_ctx: InterpolationContext) -> None:
    """Trigger an ordinary conversion failure."""
    logger = interpolation_ctx.handler_logger
    assert logger is not None, "logger is not None should hold"
    interpolation_ctx.rendered = logger.info("%d", "not a number")


@when("the caller logs a percent message one byte over the output limit")
def when_logs_over_limit(interpolation_ctx: InterpolationContext) -> None:
    """Log a percent message whose argument is one byte over the limit."""
    logger = interpolation_ctx.handler_logger
    assert logger is not None, "logger is not None should hold"
    payload = "a" * (MESSAGE_LIMIT_BYTES + 1)
    interpolation_ctx.rendered = logger.info("%s", payload)


@when("the handler is drained")
def when_handler_drained(interpolation_ctx: InterpolationContext) -> None:
    """Flush the handler so the record reaches the file."""
    if interpolation_ctx.handler_logger is not None:
        _drain(interpolation_ctx)


@then(parsers.parse('the emitted message is "{expected}"'))
def then_emitted_message(
    interpolation_ctx: InterpolationContext, expected: str
) -> None:
    """Assert the handler's file holds exactly the expected formatted record."""
    contents = _read_output(interpolation_ctx)
    expected_line = f"{interpolation_ctx.logger_name} [INFO] {expected}\n"
    assert contents == expected_line, (
        f"the emitted output should be exactly {expected_line!r}; "
        f"file held {contents!r}"
    )


@then("the call returns None and the hook was not invoked")
def then_call_none_no_hook(interpolation_ctx: InterpolationContext) -> None:
    """Assert the disabled call returned ``None`` and ran no conversion hook."""
    assert interpolation_ctx.rendered is None, (
        "interpolation_ctx.rendered is None should hold"
    )
    assert interpolation_ctx.hooks == [], (
        f"a disabled call invoked conversion hooks: {interpolation_ctx.hooks}"
    )


@then("the formatting error counter increases once")
def then_error_counter_once(interpolation_ctx: InterpolationContext) -> None:
    """Assert one formatting error was counted."""
    logger = interpolation_ctx.handler_logger
    assert logger is not None, "logger is not None should hold"
    delta = logger.get_message_format_errors() - interpolation_ctx.errors_before
    assert delta == 1, f"expected one formatting error, counted {delta}"


@then("the emitted message fits the output limit and ends with the truncation marker")
def then_truncated_output(interpolation_ctx: InterpolationContext) -> None:
    """Assert the *drained file* holds a clipped message ending with the marker.

    Reading the file rather than the return value proves the queued record
    itself was clipped. The default formatter adds a ``name [LEVEL] `` prefix,
    which is stripped before measuring because the limit applies to the record
    message.
    """
    contents = _read_output(interpolation_ctx)
    prefix = f"{interpolation_ctx.logger_name} [INFO] "
    assert prefix in contents, (
        "the drained file should hold the formatted record; "
        f"it ended with {contents[-80:]!r}"
    )
    message = contents[contents.index(prefix) + len(prefix) :].rstrip("\n")
    encoded = message.encode("utf-8")
    assert len(encoded) <= MESSAGE_LIMIT_BYTES, (
        f"the queued message used {len(encoded)} bytes"
    )
    assert message.endswith(MARKER), "the queued message must end with the marker"


@then("the truncation counter increases once")
def then_truncation_counter_once(interpolation_ctx: InterpolationContext) -> None:
    """Assert one truncation was counted."""
    logger = interpolation_ctx.handler_logger
    assert logger is not None, "logger is not None should hold"
    delta = logger.get_message_truncations() - interpolation_ctx.truncations_before
    assert delta == 1, f"expected one truncation, counted {delta}"
