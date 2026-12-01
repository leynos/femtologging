"""Failure-containment tests for message interpolation.

Purpose
-------
Pin the boundary's failure policy: an ordinary exception becomes the fixed
``<message formatting failed>`` sentinel and increments the format-error counter
once; ``MemoryError`` and exceptions outside ``Exception`` propagate with no
record and no counter change; a recursive conversion attempt is counted once and
dropped before any record is built.

Notes
-----
After each failure path a normal call proves the guard reset. Re-entry through a
second logger and a logging filter runs in a bounded child interpreter, because
a guard that failed to reset would recurse until the stack gave out and would
take the pytest process with it. The child prints a completion marker only
after the re-entrant call returns.

Examples
--------
>>> from femtologging import FemtoLogger
>>> logger = FemtoLogger("failure.contract")
>>> logger.set_level("INFO")
>>> logger.info("%d", "not a number")
'failure.contract [INFO] <message formatting failed>'
>>> logger.get_message_format_errors()
1

"""

from __future__ import annotations

import collections

import pytest

from femtologging import FemtoLogger
from tests.message_interpolation_support import MESSAGE_LIMIT_BYTES
from tests.reentrant_finalizer_support import (
    MESSAGE_FINALIZER_MARKER,
    MESSAGE_FINALIZER_SCENARIO,
    MESSAGE_REENTRY_MARKER,
    MESSAGE_REENTRY_SCENARIO,
    MESSAGE_SENTINEL_MARKER,
    MESSAGE_SENTINEL_SCENARIO,
    run_reentrant_finalizer_script,
)

SENTINEL = "<message formatting failed>"
_PREFIX = "failure.contract [INFO] "


def record_message(rendered: str | None) -> str | None:
    """Return the record message from a default-formatted rendering.

    Returns
    -------
    str | None
        The text after the ``failure.contract [INFO] `` prefix, or ``None``.
    """
    if rendered is None:
        return None
    assert rendered.startswith(_PREFIX), (
        f"expected the default layout prefix {_PREFIX!r}; got {rendered!r}"
    )
    return rendered[len(_PREFIX) :]


@pytest.fixture
def logger() -> FemtoLogger:
    """Return an enabled standalone ``failure.contract`` logger.

    Returns
    -------
    FemtoLogger
        A standalone logger enabled for INFO and above.
    """
    instance = FemtoLogger("failure.contract")
    instance.set_level("INFO")
    return instance


def test_format_mismatch_is_contained(logger: FemtoLogger) -> None:
    """A percent conversion mismatch emits the sentinel and counts once."""
    before = logger.get_message_format_errors()
    assert record_message(logger.info("%d", "not a number")) == SENTINEL, (
        'record_message(logger.info("%d", "not a number")) == ... should hold'
    )
    assert logger.get_message_format_errors() == before + 1, (
        "logger.get_message_format_errors() == before + 1 should hold"
    )


def test_brace_key_error_is_contained(logger: FemtoLogger) -> None:
    """A missing brace field is contained.

    A no-argument brace message is literal by design, so this passes a mapping
    argument: ``{missing}`` then fails on the absent key.
    """
    before = logger.get_message_format_errors()
    assert (
        record_message(logger.info("{missing}", {"present": 1}, message_style="{"))
        == SENTINEL
    ), 'record_message(logger.info("{missing}", {"present": 1... should hold'
    assert logger.get_message_format_errors() == before + 1, (
        "logger.get_message_format_errors() == before + 1 should hold"
    )


def test_raising_str_is_contained(logger: FemtoLogger) -> None:
    """A raising ``__str__`` on a non-string message is contained."""

    class Explodes:
        """A message whose ``__str__`` raises an ordinary exception."""

        def __str__(self) -> str:
            """Raise an ordinary exception to exercise containment."""
            message = "boom"
            raise RuntimeError(message)

    before = logger.get_message_format_errors()
    assert record_message(logger.info(Explodes())) == SENTINEL, (
        "record_message(logger.info(Explodes())) == SENTINEL should hold"
    )
    assert logger.get_message_format_errors() == before + 1, (
        "logger.get_message_format_errors() == before + 1 should hold"
    )


def test_raising_mapping_methods_are_contained(logger: FemtoLogger) -> None:
    """A mapping whose truthiness raises is contained."""

    class BadMapping(collections.UserDict[str, object]):
        """A mapping whose truthiness check raises."""

        def __bool__(self) -> bool:
            """Raise an ordinary exception when the boundary tests truthiness."""
            message = "truthiness boom"
            raise RuntimeError(message)

    before = logger.get_message_format_errors()
    assert record_message(logger.info("%(x)s", BadMapping(x=1))) == SENTINEL, (
        'record_message(logger.info("%(x)s", BadMapping(x=1)))... should hold'
    )
    assert logger.get_message_format_errors() == before + 1, (
        "logger.get_message_format_errors() == before + 1 should hold"
    )


def test_guard_resets_after_ordinary_failure(logger: FemtoLogger) -> None:
    """After a contained failure, a normal call still works."""
    assert record_message(logger.info("%d", "bad")) == SENTINEL, (
        'record_message(logger.info("%d", "bad")) == SENTINEL should hold'
    )
    assert record_message(logger.info("recovered %s", "fine")) == "recovered fine", (
        'record_message(logger.info("recovered %s", "fine")) =... should hold'
    )


@pytest.mark.parametrize(
    "fatal", [MemoryError, KeyboardInterrupt, SystemExit, GeneratorExit]
)
def test_fatal_exceptions_propagate(
    logger: FemtoLogger, fatal: type[BaseException]
) -> None:
    """Fatal exceptions propagate and leave the counters and guard unchanged."""

    class RaisesFatal:
        """A message whose ``__str__`` raises a fatal exception."""

        def __str__(self) -> str:
            """Raise the parametrised fatal exception."""
            message = "fatal"
            raise fatal(message)

    errors_before = logger.get_message_format_errors()
    truncations_before = logger.get_message_truncations()
    with pytest.raises(fatal):
        logger.info(RaisesFatal())
    assert logger.get_message_format_errors() == errors_before, (
        "logger.get_message_format_errors() == errors_be... should hold"
    )
    assert logger.get_message_truncations() == truncations_before, (
        "logger.get_message_truncations() == truncations... should hold"
    )
    # The guard reset, so a later call converts normally.
    assert record_message(logger.info("still %s", "alive")) == "still alive", (
        'record_message(logger.info("still %s", "alive")) == "... should hold'
    )


def test_truncation_increments_once(logger: FemtoLogger) -> None:
    """A clipped successful message increments the truncation counter once."""
    before = logger.get_message_truncations()
    message = record_message(logger.info("%s", "a" * (MESSAGE_LIMIT_BYTES + 1)))
    assert message is not None, "message is not None should hold"
    assert message.endswith("..."), 'message.endswith("...") should hold'
    assert logger.get_message_truncations() == before + 1, (
        "logger.get_message_truncations() == before + 1 should hold"
    )


def test_reentrant_conversion_is_dropped_and_counted() -> None:
    """A conversion that logs again is counted once and dropped before filters.

    Runs in a child interpreter: without the guard the recursion would exhaust
    the stack and take down the test process. The marker is printed only after
    the re-entrant call returns, so a deadlock fails the test.
    """
    run_reentrant_finalizer_script(MESSAGE_REENTRY_SCENARIO, MESSAGE_REENTRY_MARKER)


def test_33_arguments_are_dropped_inside_an_active_conversion() -> None:
    """A nested 33-argument call is dropped before filters, not dispatched.

    The argument-count failure must respect the caller-thread guards: a call
    made while a conversion is active is counted and dropped, so the sentinel
    it would otherwise emit cannot reach a logging filter.
    """
    from femtologging import (
        ConfigBuilder,
        LoggerConfigBuilder,
        PythonCallbackFilterBuilder,
        get_logger,
        reset_manager,
    )

    reset_manager()
    inner_filter_calls: list[str] = []

    def inner_filter(record: object) -> bool:
        """Record that the inner logger's filter ran, and accept."""
        inner_filter_calls.append(type(record).__name__)
        return True

    (
        ConfigBuilder()
        .with_filter("inner", PythonCallbackFilterBuilder(inner_filter))
        .with_logger(
            "guard.inner",
            LoggerConfigBuilder().with_level("INFO").with_filters(["inner"]),
        )
        .with_root_logger(LoggerConfigBuilder().with_level("INFO"))
        .build_and_init()
    )
    inner = get_logger("guard.inner")

    class NestedThirtyThree:
        """A message that makes a nested 33-argument call while converting."""

        def __str__(self) -> str:
            """Make the nested call and render its result."""
            return f"outer {inner.info('%s', *range(33))}"

    outer = FemtoLogger("guard.outer")
    outer.set_level("INFO")
    errors_before = inner.get_message_format_errors()
    rendered = outer.info(NestedThirtyThree())
    assert rendered is not None, "the outer conversion must complete"
    assert inner.get_message_format_errors() == errors_before + 1, (
        "the nested call must be counted once"
    )
    assert not inner_filter_calls, (
        "the nested sentinel must not reach the inner logger's filter"
    )
    reset_manager()


def test_sentinel_filter_cannot_reenter_conversion() -> None:
    """A filter that logs while the sentinel is dispatching is dropped, not recursed.

    Runs in a child interpreter: without the sentinel-dispatch guard the nested
    conversion would recurse until the stack gave out.
    """
    run_reentrant_finalizer_script(MESSAGE_SENTINEL_SCENARIO, MESSAGE_SENTINEL_MARKER)


def test_conversion_temporary_finalizer_cannot_reenter() -> None:
    """A finalizer that logs while the conversion guard is held is dropped.

    Runs in a child interpreter because a guard that failed to cover reference
    cleanup would let the finalizer's conversion recurse.
    """
    run_reentrant_finalizer_script(MESSAGE_FINALIZER_SCENARIO, MESSAGE_FINALIZER_MARKER)
