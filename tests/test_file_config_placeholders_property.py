r"""Property tests comparing the placeholder scanner with the old regex.

``tests/test_file_config_placeholders.py`` pins the scanner's semantics with
named and parameterized cases. Those cases sample relations that should hold
over the whole input space, so they are stated here as properties instead: the
linear scanner yields exactly the spans and names that ``finditer`` reports,
and expansion produces the same text or the same diagnostic as the previous
``re.sub`` implementation.
"""

from __future__ import annotations

import re
import typing as typ
from unittest import mock

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

import femtologging._placeholders as placeholders
from femtologging._placeholders import (
    _expand_placeholders,
    _ExpansionBudget,
    _iter_placeholders,
)
from femtologging.file_config import _MAX_EXPANDED_HANDLER_ARGS_CHARS

if typ.TYPE_CHECKING:
    import collections.abc as cabc

_PER_PLACEHOLDER_ORACLE = re.compile(r"%\(([^)]+)\)s")

_ALPHABET = st.sampled_from(("%", "(", ")", "s", "a", "b", " ", "\n", "é", "-"))

_PLAIN_TEXT = st.text(alphabet=_ALPHABET, max_size=40)

# Hypothesis requires length-one alphabet elements, so the nested opener the
# name group can absorb is built from separate `%` and `(` characters here.
_NAME = st.text(
    alphabet=st.sampled_from(("a", "b", " ", "é", "%", "(", "\n")),
    min_size=1,
    max_size=8,
)

_FRAGMENTS = st.one_of(
    _PLAIN_TEXT,
    st.just("%%"),
    st.just("%("),
    st.just(")"),
    st.just(")s"),
    st.just("%()s"),  # empty name
    st.just("%(a)d"),  # wrong suffix
    st.just("%(a)"),  # no suffix at all
    st.just("%(%(a)s"),  # nested opener resolved by one closer
    st.tuples(st.just("%("), _NAME, st.just(")s")).map("".join),
    st.tuples(st.just("%("), _NAME, st.just(")d")).map("".join),
    st.tuples(st.just("%("), st.just("%("), _NAME, st.just(")s")).map("".join),
)

_STRUCTURED_TEXT = st.lists(_FRAGMENTS, max_size=6).map("".join)

_KEYS = ("a", "b", "space key", "naïve", "nested%(key")
_DEFAULT_VALUES = ("plain", "%(a)s", "%%", "line\nbreak", "")
_DEFAULTS = st.dictionaries(
    keys=st.sampled_from(_KEYS),
    values=st.sampled_from(_DEFAULT_VALUES),
    max_size=4,
)


def _oracle_expand(value: str, defaults: cabc.Mapping[str, str]) -> str:
    """Expand *value* with the previous regex implementation as an oracle."""

    def replacer(match: re.Match[str]) -> str:
        """Resolve one regex match against *defaults*."""
        key = match.group(1)
        if key not in defaults:
            msg = f"unknown placeholder {key!r} in {value!r}"
            raise ValueError(msg)
        return defaults[key]

    return _PER_PLACEHOLDER_ORACLE.sub(replacer, value)


def _oracle_outcome(
    value: str, defaults: cabc.Mapping[str, str]
) -> tuple[str | None, str | None]:
    """Return the oracle's expanded text, or its error message."""
    try:
        return _oracle_expand(value, defaults), None
    except ValueError as oracle_error:
        return None, str(oracle_error)


def _expand(value: str, defaults: dict[str, str]) -> str:
    """Expand *value* with a fresh production-sized budget."""
    return _expand_placeholders(
        value,
        defaults,
        _ExpansionBudget(_MAX_EXPANDED_HANDLER_ARGS_CHARS).reserve_for(
            handler_id="h", field="args"
        ),
    )


@settings(max_examples=200, deadline=None)
@given(value=_STRUCTURED_TEXT, defaults=_DEFAULTS)
def test_expansion_agrees_with_the_regex_oracle(
    value: str, defaults: dict[str, str]
) -> None:
    """Expansion yields the oracle's text or raises its diagnostic."""
    expected, expected_error = _oracle_outcome(value, defaults)

    if expected_error is None:
        assert expected is not None, "the oracle reports text only with no error"
        assert _expand(value, defaults) == expected, (
            f"expanding {value!r} with {defaults!r} must yield the oracle's text"
        )
    else:
        with pytest.raises(ValueError, match=re.escape(expected_error)) as raised:
            _expand(value, defaults)
        assert str(raised.value) == expected_error, (
            "the diagnostic must match the oracle exactly, with no extra text"
        )


@settings(max_examples=200, deadline=None)
@given(value=st.one_of(_PLAIN_TEXT, _STRUCTURED_TEXT))
def test_scanner_matches_regex_finditer(value: str) -> None:
    """Span offsets and names agree with ``finditer`` on generated input."""
    expected = [
        (match.start(), match.end(), match.group(1))
        for match in _PER_PLACEHOLDER_ORACLE.finditer(value)
    ]

    assert list(_iter_placeholders(value)) == expected, (
        f"scanner spans and names must match finditer on {value!r}"
    )


@settings(max_examples=200, deadline=None)
@given(value=_STRUCTURED_TEXT, defaults=_DEFAULTS, limit=st.integers(0, 20))
def test_expansion_budget_accepts_exactly_when_the_result_fits(
    value: str,
    defaults: dict[str, str],
    limit: int,
) -> None:
    """A field is accepted iff its full expansion fits the remaining budget."""
    expected, expected_error = _oracle_outcome(value, defaults)
    budget = _ExpansionBudget(limit)
    reserve = budget.reserve_for(handler_id="h", field="args")

    if expected_error is not None:
        # A small budget can reject before the unknown name is reached, so
        # only the production-budget property pins that exact diagnostic.
        with pytest.raises(ValueError, match=r"unknown placeholder|cumulative limit"):
            _expand_placeholders(value, defaults, reserve)
        return

    assert expected is not None, "the oracle reports text only with no error"
    if len(expected) <= limit:
        assert _expand_placeholders(value, defaults, reserve) == expected, (
            "an accepted field must equal the oracle's expansion"
        )
        assert len(expected) <= limit, "an accepted output cannot exceed the budget"
        return

    def _fail_assembly(_parts: list[str]) -> str:
        """Fail if a rejected field is assembled."""
        msg = "assembly must not run after a budget rejection"
        raise AssertionError(msg)

    with (
        mock.patch.object(placeholders, "_assemble_parts", _fail_assembly),
        pytest.raises(ValueError, match="cumulative limit") as raised,
    ):
        _expand_placeholders(value, defaults, reserve)
    assert "characters" in str(raised.value), (
        "the rejection must report the attempted character count"
    )


@settings(max_examples=200, deadline=None)
@given(
    fields=st.lists(
        st.text(alphabet=st.sampled_from(("a", "b", " ", "é", "-")), max_size=8),
        min_size=1,
        max_size=4,
    ),
    limit=st.integers(0, 20),
)
def test_cumulative_budget_is_shared_across_fields(
    fields: list[str],
    limit: int,
) -> None:
    """Fields consume one budget in order and stop iff the total exceeds it."""
    budget = _ExpansionBudget(limit)
    used = 0
    for index, field in enumerate(fields):
        reserve = budget.reserve_for(handler_id="h", field=f"field{index}")
        if used + len(field) > limit:
            with pytest.raises(ValueError, match="cumulative limit"):
                _expand_placeholders(field, {}, reserve)
            return
        assert _expand_placeholders(field, {}, reserve) == field, (
            "an accepted field must survive unchanged"
        )
        used += len(field)
    assert used <= limit, "accepted fields must stay within the shared budget"
