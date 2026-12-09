r"""Measure caller-side message interpolation cost with pyperf.

Purpose
-------
Record the cost of the caller-side message boundary for literal calls and for
percent and brace argument calls, so a later change can be compared against a
stable baseline. This is a narrow caller-only experiment: it measures no
queued throughput, latency percentile, or memory, and it does not satisfy the
release benchmark workstream.

Notes
-----
The logger is a standalone ``FemtoLogger`` with propagation disabled and no
handlers, so a call formats and returns without starting handler I/O. It is
built once, outside the timed functions. For every case the script checks the
returned text against an expected value and requires that no record was
dropped, no formatting error was counted, and nothing was truncated.

The pre-change baseline required by the ExecPlan could not be captured because
implementation began before measurement. The script still establishes a
candidate baseline with the case names the plan fixes, so a later change can be
compared against it.

Run with pyperf's ordinary runner arguments, for example::

    uv run --locked python scripts/measure_message_boundary.py --rigorous \\
        -o /tmp/351-after.json

Examples
--------
>>> preformatted_percent()
'user Ada logged in'
>>> preformatted_brace()
'user Ada logged in'
"""

from __future__ import annotations

import collections.abc as cabc
import typing as typ

import pyperf

from femtologging import FemtoLogger

LOGGER_NAME = "message-cost"
ENABLED_LEVEL = "INFO"
DISABLED_LEVEL = "ERROR"


def build_logger(level: str) -> FemtoLogger:
    """Return a standalone logger at *level*, with no handlers or propagation."""
    logger = FemtoLogger(LOGGER_NAME)
    logger.set_level(level)
    logger.set_propagate(False)
    return logger


def preformatted_percent() -> str:
    """Format a percent message on the caller and return the text.

    The caller-side formatting is part of the measured work for the
    caller-preformatted case, so this helper is called inside the timed
    function rather than precomputed.

    Returns
    -------
    str
        The formatted message text ``user Ada logged in``.
    """
    # Percent formatting is exactly the caller-side work this case measures, so
    # an f-string would change what is being timed.
    # Percent formatting is the caller-side work under measurement.
    # pylint: disable-next=consider-using-f-string
    return "user %s logged in" % ("Ada",)  # ruff: ignore[printf-string-formatting] measures percent formatting


def preformatted_brace() -> str:
    """Format a brace message on the caller and return the text.

    Returns
    -------
    str
        The formatted message text ``user Ada logged in``.
    """
    # Brace formatting is the caller-side work this case measures, so an
    # f-string would change what is being timed.
    return "user {} logged in".format("Ada")  # pylint: disable=consider-using-f-string


def _expect(rendered: str | None, expected: str | None, case: str) -> None:
    """Fail unless *rendered* equals *expected*, distinguishing ``None``.

    A disabled case expects ``None`` from the call; an enabled case expects text.
    Treating ``None`` and the empty string as equal would hide a call that
    returned the wrong one.

    Raises
    ------
    SystemExit
        When the call returned something other than the expected value.
    """
    if rendered != expected:
        message = f"{case}: expected {expected!r}, got {rendered!r}"
        raise SystemExit(message)


def _require_clean(logger: FemtoLogger, case: str) -> None:
    """Fail when *logger* reports a drop, formatting error, or truncation."""
    if logger.get_dropped() != 0:
        message = f"{case}: {logger.get_dropped()} records were dropped"
        raise SystemExit(message)
    for name in ("get_message_format_errors", "get_message_truncations"):
        getter = getattr(logger, name, None)
        if callable(getter) and getter() != 0:
            message = f"{case}: {name}() reports {getter()}"
            raise SystemExit(message)


# Each case pairs a timed function with the level its logger runs at and the
# exact text the first call must return. The disabled cases must return None.
#: One timed callable, the level its logger runs at, and its expected text.
type CaseSpec = tuple[cabc.Callable[[FemtoLogger], str | None], str, str | None]

CASES: typ.Final[dict[str, CaseSpec]] = {
    "disabled-literal": (
        lambda logger: logger.info("hello world"),
        DISABLED_LEVEL,
        None,
    ),
    "enabled-literal": (
        lambda logger: logger.info("hello world"),
        ENABLED_LEVEL,
        f"{LOGGER_NAME} [INFO] hello world",
    ),
    "caller-preformatted-percent": (
        lambda logger: logger.info(preformatted_percent()),
        ENABLED_LEVEL,
        f"{LOGGER_NAME} [INFO] user Ada logged in",
    ),
    "caller-preformatted-brace": (
        lambda logger: logger.info(preformatted_brace()),
        ENABLED_LEVEL,
        f"{LOGGER_NAME} [INFO] user Ada logged in",
    ),
    "enabled-percent": (
        lambda logger: logger.info("user %s logged in", "Ada"),
        ENABLED_LEVEL,
        f"{LOGGER_NAME} [INFO] user Ada logged in",
    ),
    "enabled-brace": (
        lambda logger: logger.info("user {} logged in", "Ada", message_style="{"),
        ENABLED_LEVEL,
        f"{LOGGER_NAME} [INFO] user Ada logged in",
    ),
    "disabled-percent": (
        lambda logger: logger.info("user %s logged in", "Ada"),
        DISABLED_LEVEL,
        None,
    ),
    "disabled-brace": (
        lambda logger: logger.info("user {} logged in", "Ada", message_style="{"),
        DISABLED_LEVEL,
        None,
    ),
}


def probe_argument_support() -> bool:
    """Return whether this runtime accepts message arguments.

    A pre-0.2.0-beta2 runtime raises ``TypeError`` for a percent argument call.
    Probing outside the timed region lets the script record those cases as
    unsupported on the old revision instead of failing or silently emulating
    them.

    Returns
    -------
    bool
        ``True`` when the runtime accepted a percent argument call.
    """
    logger = build_logger(ENABLED_LEVEL)
    try:
        logger.info("probe %s", "value")
    except TypeError:
        return False
    return True


#: Cases that need message-argument support; skipped where it is absent.
ARGUMENT_CASES = frozenset({
    "enabled-percent",
    "enabled-brace",
    "disabled-percent",
    "disabled-brace",
})


def main() -> None:
    """Register every supported case with pyperf and run the suite."""
    supports_arguments = probe_argument_support()
    runner = pyperf.Runner()
    for case, (function, level, expected) in CASES.items():
        if case in ARGUMENT_CASES and not supports_arguments:
            print(f"{case}: unsupported on this runtime (message arguments raise)")
            continue
        logger = build_logger(level)
        _expect(function(logger), expected, case)
        _require_clean(logger, case)
        runner.bench_func(case, function, logger)
        _require_clean(logger, case)


if __name__ == "__main__":
    main()
