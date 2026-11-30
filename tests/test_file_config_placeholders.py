r"""Tests for placeholder scanning and raw handler parameter limits.

The earlier implementation expanded ``%(name)s`` with ``re.sub`` and the
pattern ``%\(([^)]+)\)s``. Its name group admits nested ``%(`` openers, so
many unterminated openers made the engine restart at every opener and rescan
an overlapping suffix: quadratic work on malformed input. These tests pin the
linear scanner's semantics, count searched spans through an injected ``find``
seam rather than timing anything, and cover the raw handler parameter limit.
"""

from __future__ import annotations

import re
import typing as typ

import pytest

from femtologging._placeholders import (
    _expand_placeholders,
    _ExpansionBudget,
    _iter_placeholders,
)
from femtologging.file_config import (
    _MAX_EXPANDED_HANDLER_ARGS_CHARS,
    _MAX_HANDLER_PARAMETER_CHARS,
)
from tests.file_config_placeholder_shapes import SCAN_BUILDERS

if typ.TYPE_CHECKING:
    import collections.abc as cabc

_ORACLE = re.compile(r"%\(([^)]+)\)s")

_PLACEHOLDER_CASES = [
    pytest.param("()", {}, "()", id="no-placeholder"),
    pytest.param(
        "('%(dir)s/app.log',)",
        {"dir": "/var/log"},
        "('/var/log/app.log',)",
        id="single-substitution",
    ),
    pytest.param("%(a)s%(b)s", {"a": "1", "b": "2"}, "12", id="adjacent"),
    pytest.param("%(a)s/%(a)s", {"a": "x"}, "x/x", id="repeated"),
    pytest.param("%(naïve)s", {"naïve": "✓"}, "✓", id="unicode-name"),
    pytest.param("%(line\nbreak)s", {"line\nbreak": "ok"}, "ok", id="newline-name"),
    pytest.param(
        "%(with space)s", {"with space": "ok"}, "ok", id="space-containing-name"
    ),
    pytest.param("100%% done", {}, "100%% done", id="percent-signs-untouched"),
    pytest.param("%%(a)s", {"a": "x"}, "%x", id="no-percent-escaping"),
    pytest.param("%(a", {}, "%(a", id="missing-closer"),
    pytest.param("%(a)", {}, "%(a)", id="missing-suffix"),
    pytest.param("%(a)d", {}, "%(a)d", id="wrong-suffix"),
    pytest.param("%(name) s", {}, "%(name) s", id="space-before-suffix"),
    pytest.param(
        "%(bad)q%(name)s",
        {"name": "N"},
        "%(bad)qN",
        id="failed-candidate-before-valid",
    ),
    pytest.param("%((name)s", {"(name": "X"}, "X", id="double-open-paren"),
    pytest.param("%()s", {}, "%()s", id="empty-name"),
    pytest.param("%(x)%(a)s", {"a": "A"}, "%(x)A", id="failed-candidate-then-valid"),
    pytest.param(
        "%(outer%(inner)s",
        {"outer%(inner": "X"},
        "X",
        id="nested-opener-in-name",
    ),
    pytest.param(
        "%(a)s",
        {"a": "%(b)s", "b": "B"},
        "%(b)s",
        id="replacement-not-rescanned",
    ),
]


# Subclassing str is the only way to observe that the production default
# delegates to str.find; collections.UserString defines its own find and would
# not exercise the same dispatch.
class _CountingStr(str):  # ruff: ignore[subclass-builtin] observe str.find
    """A string that counts ``find`` calls, proving the default search path."""

    find_calls: int

    def __init__(self, value: str) -> None:
        """Initialise the counter for *value*."""
        super().__init__()
        self.find_calls = 0

    def find(
        self,
        sub: str,
        start: typ.SupportsIndex | None = None,
        end: typ.SupportsIndex | None = None,
        /,
    ) -> int:
        """Delegate to ``str.find`` while counting the call."""
        self.find_calls += 1
        return super().find(sub, start, end)


class _RecordingFind:
    """A ``str.find`` replacement recording call count and searched span."""

    def __init__(self, value: str) -> None:
        """Record searches against *value*."""
        self._value = value
        self.calls = 0
        self.searched = 0

    def __call__(self, substring: str, start: int) -> int:
        """Return ``str.find``'s result while accumulating the searched span."""
        index = self._value.find(substring, start)
        self.calls += 1
        if index < 0:
            self.searched += len(self._value) - start
        else:
            self.searched += index + len(substring) - start
        return index


def _expand(
    value: str,
    defaults: dict[str, str],
    *,
    limit: int = _MAX_EXPANDED_HANDLER_ARGS_CHARS,
) -> str:
    """Expand *value* with a fresh budget, as one translation would."""
    return _expand_placeholders(
        value,
        defaults,
        _ExpansionBudget(limit).reserve_for(handler_id="h", field="args"),
    )


def _assert_matches_oracle(value: str) -> None:
    """Assert the scanner's spans and names agree with ``finditer``."""
    expected = [
        (match.start(), match.end(), match.group(1))
        for match in _ORACLE.finditer(value)
    ]
    assert list(_iter_placeholders(value)) == expected, (
        "scanner spans and names must match the regex oracle"
    )


@pytest.mark.parametrize(("value", "defaults", "expected"), _PLACEHOLDER_CASES)
def test_expand_placeholders_matches_the_documented_semantics(
    value: str, defaults: dict[str, str], expected: str
) -> None:
    """Valid, malformed, and nested forms expand exactly as documented."""
    assert _expand(value, defaults) == expected, (
        f"expanding {value!r} must yield {expected!r}"
    )


def test_expand_placeholders_reports_the_first_unknown_name() -> None:
    """The error quotes the first unknown name and the original value."""
    value = "%(known)s then %(missing)s then %(also_missing)s"

    with pytest.raises(ValueError, match="unknown placeholder 'missing'") as raised:
        _expand(value, {"known": "K"})

    expected = f"unknown placeholder 'missing' in {value!r}"
    assert str(raised.value) == expected, (
        "the diagnostic must quote the first unknown name and the input"
    )


def test_expand_placeholders_reports_a_missing_name_after_a_percent_sign() -> None:
    """A placeholder after a literal percent still resolves its own name."""
    value = "%%(missing)s"

    with pytest.raises(ValueError, match="unknown placeholder 'missing'") as raised:
        _expand(value, {})

    expected = f"unknown placeholder 'missing' in {value!r}"
    assert str(raised.value) == expected, (
        "the second percent must open the placeholder, and the diagnostic "
        "must quote the whole original value"
    )


def test_expand_placeholders_handles_many_unterminated_openers() -> None:
    """Input just below the limit with no closers passes through unchanged."""
    value = "%(" * (_MAX_HANDLER_PARAMETER_CHARS // 2 - 1)
    assert len(value) < _MAX_HANDLER_PARAMETER_CHARS, (
        "the fixture must stay inside the handler parameter limit"
    )

    assert _expand(value, {}) == value, (
        "unterminated openers must pass through unchanged"
    )


@pytest.mark.parametrize(("build_value", "expected_matches"), SCAN_BUILDERS)
@pytest.mark.parametrize("size", [1_000, 10_000, 30_000])
def test_placeholder_search_work_is_bounded(
    build_value: cabc.Callable[[int], str],
    expected_matches: cabc.Callable[[int], list[tuple[int, int, str]]],
    size: int,
) -> None:
    """The scanner searches at most one input length regardless of shape.

    The old regex restarted at every ``%(`` because its name group accepted
    nested openers, so repeated malformed openers rescanned overlapping
    suffixes. Summing searched spans proves the bounded work without a timing
    assertion; expected matches are declared per shape rather than derived
    from the regex oracle, which is itself quadratic here.

    The ``distant-closer`` shape is what makes the resume point observable. A
    scanner that resumed at the opener instead of past the closer produces the
    same matches on every other shape yet searches that whole span again for
    each opener, which this bound rejects.
    """
    value = build_value(size)
    recorder = _RecordingFind(value)

    matches = list(_iter_placeholders(value, find=recorder))

    assert recorder.searched <= len(value), (
        f"{recorder.searched} searched characters exceed the "
        f"{len(value)}-character input"
    )
    assert recorder.calls > 0, (
        "the seam must observe searches; zero calls would let a scanner that "
        "ignores the seam pass both bounds"
    )
    assert recorder.calls <= len(value) + 2, (
        f"{recorder.calls} searches exceed the {len(value) + 2} allowed"
    )
    assert matches == expected_matches(size), (
        "the bounded scan must still report the shape's placeholders"
    )


def test_production_path_searches_through_str_find() -> None:
    """Omitting the seam still routes every search through ``str.find``."""
    value = _CountingStr("a=%(x)s %(bad)q")

    matches = list(_iter_placeholders(value))

    assert value.find_calls > 0, "the default path must search through str.find"
    assert matches == [(2, 7, "x")], (
        "the default path must still report the valid placeholder"
    )


@pytest.mark.parametrize(
    "value",
    [
        pytest.param("plain text", id="plain"),
        pytest.param("%(a)s", id="single"),
        pytest.param("%(a)s%(b)s", id="adjacent"),
        pytest.param("%(a", id="unterminated"),
        pytest.param("%(outer%(inner)s", id="nested"),
        pytest.param("%()s", id="empty-name"),
    ],
)
def test_iter_placeholders_matches_regex_finditer(value: str) -> None:
    """Scanner offsets and names agree with the regex oracle."""
    _assert_matches_oracle(value)
