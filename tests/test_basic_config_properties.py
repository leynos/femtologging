"""Property tests for ``basicConfig`` merge precedence and layout selection.

``tests/test_basic_config.py`` pins named cases. Two relations hold over the
whole input domain rather than at a few sample points: a supplied
``BasicConfig`` field always wins over a keyword argument, and the layout rule
uses an explicit ``format`` (with an empty string selecting message-only
output) and the standard library's default only when ``format`` is absent.
Stating them as properties keeps the named cases from impersonating coverage
of an open-ended domain.
"""

from __future__ import annotations

import collections.abc as cabc
import sys
import typing as typ

import pytest
from hypothesis import given
from hypothesis import strategies as st

from femtologging import BasicConfig, FemtoHandler
from femtologging._basic_config import (
    DEFAULT_BASIC_CONFIG_FORMAT,
    _formatter_for,
    _merge_basic_config,
    _validate_formatting,
)

_OPTIONAL_TEXT = st.none() | st.text()
_OPTIONAL_STREAMS = st.none() | st.sampled_from((sys.stdout, sys.stderr))
_OPTIONAL_LEVELS = (
    st.none() | st.sampled_from(("TRACE", "INFO", "DEBUG")) | st.integers(min_value=0)
)
_CONFIGS = st.builds(
    BasicConfig,
    level=_OPTIONAL_LEVELS,
    filename=_OPTIONAL_TEXT,
    stream=_OPTIONAL_STREAMS,
    force=st.booleans(),
    handlers=st.none() | st.just(()),
    format=_OPTIONAL_TEXT,
    datefmt=_OPTIONAL_TEXT,
)

_KWARG_VALUES: st.SearchStrategy[object] = st.one_of(
    st.none(), st.text(), st.booleans(), st.integers(), st.just(sys.stdout)
)
_KWARG_KEYS = (
    "level",
    "filename",
    "stream",
    "force",
    "handlers",
    "format",
    "datefmt",
)
_KWARGS: st.SearchStrategy[dict[str, object]] = st.dictionaries(
    keys=st.sampled_from(_KWARG_KEYS),
    values=_KWARG_VALUES,
)

_NON_STRINGS = st.one_of(
    st.integers(),
    st.booleans(),
    st.floats(allow_nan=False),
    st.lists(st.integers()),
)

type HandlerIterable = cabc.Iterable[FemtoHandler]


@given(config=_CONFIGS, kwargs=_KWARGS)
def test_merge_prefers_non_none_object_fields(
    config: BasicConfig, kwargs: dict[str, object]
) -> None:
    """Every value a ``BasicConfig`` sets overrides the keyword argument."""
    merged = _merge_basic_config(config, kwargs)

    for field in ("level", "filename", "stream", "format", "datefmt"):
        object_value = getattr(config, field)
        expected = object_value if object_value is not None else kwargs.get(field)
        assert getattr(merged, field) == expected, (
            f"merge must prefer {field}={object_value!r} over "
            f"the keyword value {kwargs.get(field)!r}"
        )

    expected_handlers = (
        config.handlers if config.handlers is not None else kwargs.get("handlers")
    )
    assert merged.handlers == expected_handlers, (
        "merge must prefer the object's handlers over the keyword value"
    )
    assert merged.force is config.force, (
        "a supplied BasicConfig owns force, including its False value"
    )


@given(kwargs=_KWARGS)
def test_merge_uses_keyword_values_without_an_object(
    kwargs: dict[str, object],
) -> None:
    """Without a ``BasicConfig``, keyword arguments supply every value."""
    merged = _merge_basic_config(None, kwargs)

    assert merged.level == kwargs.get("level"), (
        f"level must come from the keywords, got {merged.level!r}"
    )
    assert merged.filename == kwargs.get("filename"), (
        f"filename must come from the keywords, got {merged.filename!r}"
    )
    assert merged.stream == kwargs.get("stream"), (
        f"stream must come from the keywords, got {merged.stream!r}"
    )
    assert merged.handlers == kwargs.get("handlers"), (
        f"handlers must come from the keywords, got {merged.handlers!r}"
    )
    assert merged.format == kwargs.get("format"), (
        f"format must come from the keywords, got {merged.format!r}"
    )
    assert merged.datefmt == kwargs.get("datefmt"), (
        f"datefmt must come from the keywords, got {merged.datefmt!r}"
    )
    assert merged.force is bool(kwargs.get("force")), (
        f"force must come from the keywords, got {merged.force!r}"
    )


@given(format_value=_OPTIONAL_TEXT, datefmt=_OPTIONAL_TEXT)
def test_formatter_selection_follows_the_baseline(
    format_value: str | None, datefmt: str | None
) -> None:
    """An explicit format is used, except that ``""`` means message-only."""
    formatter = _formatter_for(BasicConfig(format=format_value, datefmt=datefmt))

    if format_value is None and datefmt is None:
        assert formatter is None, "no arguments must leave the default rendering"
        return

    assert formatter is not None, "any formatting argument must build a formatter"
    fields = formatter.as_dict()
    expected_layout = (
        DEFAULT_BASIC_CONFIG_FORMAT
        if format_value is None
        else format_value or "%(message)s"
    )
    assert fields["format"] == expected_layout, (
        f"the formatter layout must be {expected_layout!r}, got {fields['format']!r}"
    )
    if datefmt is None:
        assert "datefmt" not in fields, "an omitted datefmt must not be set"
    else:
        assert fields["datefmt"] == datefmt, (
            f"the formatter date format must be {datefmt!r}, got {fields['datefmt']!r}"
        )


@given(value=_NON_STRINGS)
def test_validate_formatting_rejects_non_strings(value: object) -> None:
    """A non-string format or date format is a ``TypeError``."""
    with pytest.raises(TypeError, match="must be a string"):
        _validate_formatting(BasicConfig(format=typ.cast("str", value)))
    with pytest.raises(TypeError, match="must be a string"):
        _validate_formatting(BasicConfig(datefmt=typ.cast("str", value)))


@given(format_value=_OPTIONAL_TEXT, datefmt=_OPTIONAL_TEXT)
def test_validate_formatting_rejects_handlers_with_formatting(
    format_value: str | None, datefmt: str | None
) -> None:
    """Any formatting value conflicts with caller-supplied handlers."""
    handlers = typ.cast("HandlerIterable", ())
    config = BasicConfig(
        handlers=handlers,
        format=format_value,
        datefmt=datefmt,
    )

    if format_value is None and datefmt is None:
        _validate_formatting(config)
        return

    with pytest.raises(ValueError, match="`format` or `datefmt` with `handlers`"):
        _validate_formatting(config)
