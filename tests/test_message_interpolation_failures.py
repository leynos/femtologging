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

import pytest

from femtologging import FemtoLogger
from tests.reentrant_finalizer_support import (
    MESSAGE_REENTRY_MARKER,
    MESSAGE_REENTRY_SCENARIO,
    run_reentrant_finalizer_script,
)

SENTINEL = "<message formatting failed>"
_PREFIX = "failure.contract [INFO] "


def _message(rendered: str | None) -> str | None:
    """Return the record message from a default-formatted rendering."""
    if rendered is None:
        return None
    assert rendered.startswith(_PREFIX), (
        f"expected the default layout prefix {_PREFIX!r}; got {rendered!r}"
    )
    return rendered[len(_PREFIX) :]


@pytest.fixture
def logger() -> FemtoLogger:
    """Return an enabled standalone logger."""
    instance = FemtoLogger("failure.contract")
    instance.set_level("INFO")
    return instance


def test_format_mismatch_is_contained(logger: FemtoLogger) -> None:
    """A percent conversion mismatch emits the sentinel and counts once."""
    before = logger.get_message_format_errors()
    assert _message(logger.info("%d", "not a number")) == SENTINEL
    assert logger.get_message_format_errors() == before + 1


def test_brace_key_error_is_contained(logger: FemtoLogger) -> None:
    """A missing brace field is contained.

    A no-argument brace message is literal by design, so this passes a mapping
    argument: ``{missing}`` then fails on the absent key.
    """
    before = logger.get_message_format_errors()
    assert (
        _message(logger.info("{missing}", {"present": 1}, message_style="{"))
        == SENTINEL
    )
    assert logger.get_message_format_errors() == before + 1


def test_raising_str_is_contained(logger: FemtoLogger) -> None:
    """A raising ``__str__`` on a non-string message is contained."""

    class Explodes:
        def __str__(self) -> str:
            raise RuntimeError("boom")

    before = logger.get_message_format_errors()
    assert _message(logger.info(Explodes())) == SENTINEL
    assert logger.get_message_format_errors() == before + 1


def test_raising_mapping_methods_are_contained(logger: FemtoLogger) -> None:
    """A mapping whose truthiness raises is contained."""

    class BadMapping(dict[str, object]):
        def __bool__(self) -> bool:
            raise RuntimeError("truthiness boom")

    before = logger.get_message_format_errors()
    assert _message(logger.info("%(x)s", BadMapping(x=1))) == SENTINEL
    assert logger.get_message_format_errors() == before + 1


def test_guard_resets_after_ordinary_failure(logger: FemtoLogger) -> None:
    """After a contained failure, a normal call still works."""
    assert _message(logger.info("%d", "bad")) == SENTINEL
    assert _message(logger.info("recovered %s", "fine")) == "recovered fine"


@pytest.mark.parametrize(
    "fatal", [MemoryError, KeyboardInterrupt, SystemExit, GeneratorExit]
)
def test_fatal_exceptions_propagate(
    logger: FemtoLogger, fatal: type[BaseException]
) -> None:
    """Fatal exceptions propagate and leave the counters and guard unchanged."""

    class RaisesFatal:
        def __str__(self) -> str:
            raise fatal("fatal")

    errors_before = logger.get_message_format_errors()
    truncations_before = logger.get_message_truncations()
    with pytest.raises(fatal):
        logger.info(RaisesFatal())
    assert logger.get_message_format_errors() == errors_before
    assert logger.get_message_truncations() == truncations_before
    # The guard reset, so a later call converts normally.
    assert _message(logger.info("still %s", "alive")) == "still alive"


def test_truncation_increments_once(logger: FemtoLogger) -> None:
    """A clipped successful message increments the truncation counter once."""
    before = logger.get_message_truncations()
    message = _message(logger.info("%s", "a" * (65_536 + 1)))
    assert message is not None
    assert message.endswith("...")
    assert logger.get_message_truncations() == before + 1


def test_reentrant_conversion_is_dropped_and_counted() -> None:
    """A conversion that logs again is counted once and dropped before filters.

    Runs in a child interpreter: without the guard the recursion would exhaust
    the stack and take down the test process. The marker is printed only after
    the re-entrant call returns, so a deadlock fails the test.
    """
    run_reentrant_finalizer_script(MESSAGE_REENTRY_SCENARIO, MESSAGE_REENTRY_MARKER)
