"""Unit tests for filter builders and logger filtering behaviour."""

from __future__ import annotations

import typing as typ

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from femtologging import (
    ConfigBuilder,
    LevelFilterBuilder,
    LoggerConfigBuilder,
    NameFilterBuilder,
    get_logger,
)

if typ.TYPE_CHECKING:
    from femtologging import FemtoLogger


def assert_emitted(logger: FemtoLogger, level: str, message: str, context: str) -> None:
    """Assert that ``logger`` emits a record for the given level and message.

    Parameters
    ----------
    logger:
        Logger under test.
    level:
        Level name passed to :meth:`FemtoLogger.log`.
    message:
        Message passed to :meth:`FemtoLogger.log`.
    context:
        Short description of the filtering expectation, used on failure.
    """
    assert logger.log(level, message) is not None, (
        f"{context}: {level} record {message!r} should pass the active filters"
    )


def assert_suppressed(
    logger: FemtoLogger, level: str, message: str, context: str
) -> None:
    """Assert that ``logger`` drops a record for the given level and message.

    Parameters
    ----------
    logger:
        Logger under test.
    level:
        Level name passed to :meth:`FemtoLogger.log`.
    message:
        Message passed to :meth:`FemtoLogger.log`.
    context:
        Short description of the filtering expectation, used on failure.
    """
    assert logger.log(level, message) is None, (
        f"{context}: {level} record {message!r} should be rejected by the "
        "active filters"
    )


def test_logger_with_multiple_filters() -> None:
    """Combined filters should gate log records accordingly."""
    cb = (
        ConfigBuilder()
        .with_filter("lvl", LevelFilterBuilder().with_max_level("INFO"))
        .with_filter("name", NameFilterBuilder().with_prefix("multi"))
        .with_logger(
            "multi",
            LoggerConfigBuilder().with_filters(["lvl", "name"]),
        )
        .with_root_logger(LoggerConfigBuilder().with_level("INFO"))
    )
    cb.build_and_init()
    logger = get_logger("multi")
    assert_emitted(logger, "INFO", "emit", "level and name filters both satisfied")
    assert_suppressed(logger, "DEBUG", "suppress", "record below the configured level")


def test_min_level_filter_accepts_at_or_above() -> None:
    """A minimum level keeps the alerts case working.

    A sink filtered at `ERROR` should receive `ERROR` and `CRITICAL` and reject
    everything below, which `with_max_level` cannot express.
    """
    (
        ConfigBuilder()
        .with_filter("alerts", LevelFilterBuilder().with_min_level("ERROR"))
        .with_logger("alerts", LoggerConfigBuilder().with_filters(["alerts"]))
        .with_root_logger(LoggerConfigBuilder())
        .build_and_init()
    )
    logger = get_logger("alerts")
    assert_emitted(logger, "ERROR", "emit", "at the minimum level")
    assert_emitted(logger, "CRITICAL", "emit", "above the minimum level")
    assert_suppressed(logger, "WARN", "suppress", "below the minimum level")
    assert_suppressed(logger, "INFO", "suppress", "well below the minimum level")


def test_min_and_max_level_accept_the_band_between_them() -> None:
    """Setting both bounds accepts only the inclusive band."""
    (
        ConfigBuilder()
        .with_filter(
            "band", LevelFilterBuilder().with_min_level("INFO").with_max_level("WARN")
        )
        .with_logger("band", LoggerConfigBuilder().with_filters(["band"]))
        .with_root_logger(LoggerConfigBuilder())
        .build_and_init()
    )
    logger = get_logger("band")
    assert_emitted(logger, "INFO", "emit", "the lower bound")
    assert_emitted(logger, "WARN", "emit", "the upper bound")
    assert_suppressed(logger, "DEBUG", "suppress", "below the band")
    assert_suppressed(logger, "ERROR", "suppress", "above the band")


def test_level_filter_as_dict_reports_configured_bounds() -> None:
    """The serialized builder carries only the bounds that were set."""
    min_only = LevelFilterBuilder().with_min_level("ERROR").as_dict()
    assert min_only == {"min_level": "ERROR"}, (
        f"a minimum-only builder should serialize min_level: {min_only!r}"
    )
    band = LevelFilterBuilder().with_min_level("INFO").with_max_level("WARN").as_dict()
    assert band == {"min_level": "INFO", "max_level": "WARN"}, (
        f"a band builder should serialize both bounds: {band!r}"
    )


_LEVEL_SEVERITY = {
    "TRACE": 0,
    "DEBUG": 1,
    "INFO": 2,
    "WARN": 3,
    "ERROR": 4,
    "CRITICAL": 5,
}


def _activate_level_filter(builder: LevelFilterBuilder) -> FemtoLogger:
    """Install ``builder`` on a dedicated logger and return that logger.

    The logger and root thresholds are pinned to ``TRACE`` so the filter under
    test is the only gate on the generated records.

    Returns
    -------
    FemtoLogger
        The logger carrying the filter under test.
    """
    (
        ConfigBuilder()
        .with_filter("bounds", builder)
        .with_logger(
            "bounds",
            LoggerConfigBuilder().with_level("TRACE").with_filters(["bounds"]),
        )
        .with_root_logger(LoggerConfigBuilder().with_level("TRACE"))
        .build_and_init()
    )
    return get_logger("bounds")


def _is_inverted_band(min_level: str | None, max_level: str | None) -> bool:
    """Return whether both bounds are set and the minimum is more severe.

    Returns
    -------
    bool
        True when ``min_level`` is more severe than ``max_level``.
    """
    if min_level is None or max_level is None:
        return False
    return _LEVEL_SEVERITY[min_level] > _LEVEL_SEVERITY[max_level]


def _assert_bounds_match_the_band_rule(
    min_level: str | None,
    max_level: str | None,
) -> None:
    """Assert that a bound pair follows the validation and inclusive-band rules.

    An invalid pair must fail to build; a valid pair must emit exactly the
    records between its bounds.
    """
    builder = LevelFilterBuilder()
    if min_level is not None:
        builder = builder.with_min_level(min_level)
    if max_level is not None:
        builder = builder.with_max_level(max_level)

    if min_level is None and max_level is None:
        with pytest.raises(ValueError, match="min_level or max_level is required"):
            _activate_level_filter(builder)
        return
    if _is_inverted_band(min_level, max_level):
        with pytest.raises(ValueError, match="must not be more severe"):
            _activate_level_filter(builder)
        return

    logger = _activate_level_filter(builder)
    for level, severity in _LEVEL_SEVERITY.items():
        expected = (min_level is None or severity >= _LEVEL_SEVERITY[min_level]) and (
            max_level is None or severity <= _LEVEL_SEVERITY[max_level]
        )
        emitted = logger.log(level, "probe") is not None
        assert emitted == expected, (
            f"bounds {min_level!r}..{max_level!r} gave {emitted} for {level}, "
            f"expected {expected}"
        )


@settings(max_examples=100, deadline=None)
@given(
    min_level=st.one_of(st.none(), st.sampled_from(tuple(_LEVEL_SEVERITY))),
    max_level=st.one_of(st.none(), st.sampled_from(tuple(_LEVEL_SEVERITY))),
)
def test_level_filter_accepts_exactly_the_inclusive_band(
    min_level: str | None,
    max_level: str | None,
) -> None:
    """Generated bounds follow the validation and inclusive-band rules."""
    _assert_bounds_match_the_band_rule(min_level, max_level)


def test_every_optional_bound_pair_matches_the_band_rule() -> None:
    """All 49 optional bound pairs follow the validation and band rules."""
    for min_level in (None, *_LEVEL_SEVERITY):
        for max_level in (None, *_LEVEL_SEVERITY):
            _assert_bounds_match_the_band_rule(min_level, max_level)


@pytest.mark.parametrize(
    ("first_filter", "second_filter"),
    [
        (
            ("lvl", LevelFilterBuilder().with_max_level("DEBUG")),
            None,
        ),
        (
            ("lvl", LevelFilterBuilder().with_max_level("DEBUG")),
            ("name", NameFilterBuilder().with_prefix("core")),
        ),
    ],
    ids=["remove_all_filters", "replace_with_name_filter"],
)
def test_reconfig_replaces_filters(
    first_filter: tuple[str, LevelFilterBuilder],
    second_filter: tuple[str, NameFilterBuilder] | None,
) -> None:
    """Reconfiguring should replace or drop filters as requested."""
    cb = (
        ConfigBuilder()
        .with_filter(first_filter[0], first_filter[1])
        .with_logger("core", LoggerConfigBuilder().with_filters([first_filter[0]]))
        .with_root_logger(LoggerConfigBuilder().with_level("DEBUG"))
    )
    cb.build_and_init()
    logger = get_logger("core")
    assert_suppressed(logger, "ERROR", "drop", "initial max-level DEBUG filter")

    reconfig = ConfigBuilder().with_root_logger(
        LoggerConfigBuilder().with_level("DEBUG")
    )
    if second_filter is not None:
        reconfig = reconfig.with_filter(second_filter[0], second_filter[1]).with_logger(
            "core", LoggerConfigBuilder().with_filters([second_filter[0]])
        )
    else:
        reconfig = reconfig.with_logger("core", LoggerConfigBuilder())
    reconfig.build_and_init()

    assert_emitted(
        get_logger("core"),
        "ERROR",
        "emit",
        "reconfiguration must discard the previous max-level filter",
    )


def test_reconfig_with_unknown_filter_preserves_previous_filters() -> None:
    """Unknown filters should leave previous filters intact."""
    cb = (
        ConfigBuilder()
        .with_filter("lvl", LevelFilterBuilder().with_max_level("DEBUG"))
        .with_logger("core", LoggerConfigBuilder().with_filters(["lvl"]))
        .with_root_logger(LoggerConfigBuilder().with_level("DEBUG"))
    )
    cb.build_and_init()
    logger = get_logger("core")
    assert_suppressed(logger, "ERROR", "drop", "initial max-level DEBUG filter")

    bad = (
        ConfigBuilder()
        .with_logger("core", LoggerConfigBuilder().with_filters(["missing"]))
        .with_root_logger(LoggerConfigBuilder().with_level("DEBUG"))
    )
    with pytest.raises(KeyError, match="missing"):
        bad.build_and_init()

    assert_suppressed(
        get_logger("core"),
        "ERROR",
        "still drop",
        "a rejected configuration must not disturb the installed filters",
    )


def test_filter_clearing() -> None:
    """Clearing filters should re-enable previously suppressed records."""
    cb = (
        ConfigBuilder()
        .with_filter("lvl", LevelFilterBuilder().with_max_level("DEBUG"))
        .with_logger("core", LoggerConfigBuilder().with_filters(["lvl"]))
        .with_root_logger(LoggerConfigBuilder().with_level("INFO"))
    )
    cb.build_and_init()
    logger = get_logger("core")
    assert_suppressed(logger, "INFO", "drop", "max-level DEBUG filter is installed")
    logger.clear_filters()
    assert_emitted(logger, "INFO", "emit", "filters cleared at runtime")


def test_multiple_filters_clearing() -> None:
    """Clearing multiple filters should restore emissions across checks."""
    cb = (
        ConfigBuilder()
        .with_filter("lvl", LevelFilterBuilder().with_max_level("DEBUG"))
        .with_filter("name", NameFilterBuilder().with_prefix("other"))
        .with_logger(
            "core",
            LoggerConfigBuilder().with_level("DEBUG").with_filters(["lvl", "name"]),
        )
        .with_root_logger(LoggerConfigBuilder().with_level("DEBUG"))
    )
    cb.build_and_init()
    logger = get_logger("core")
    assert_suppressed(logger, "ERROR", "blocked by level filter", "max-level DEBUG")
    assert_suppressed(logger, "DEBUG", "blocked by name", "name prefix 'other'")
    logger.clear_filters()
    assert_emitted(logger, "ERROR", "allowed now", "both filters cleared")
    assert_emitted(logger, "DEBUG", "also allowed", "both filters cleared")
