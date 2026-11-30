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

import femtologging._placeholders as placeholders
from femtologging._placeholders import (
    _expand_placeholders,
    _ExpansionBudget,
    _iter_placeholders,
)
from femtologging.file_config import (
    _MAX_EXPANDED_HANDLER_ARGS_CHARS,
    _MAX_HANDLER_PARAMETER_CHARS,
    _check_parameter_size,
    _ini_to_dict_config,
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


def _config_sections(
    *,
    args: str | None = None,
    kwargs: str | None = None,
) -> list[tuple[str, list[tuple[str, str]]]]:
    """Return parsed INI pairs for a root logger with one StreamHandler."""
    handler_entries: list[tuple[str, str]] = [
        ("class", "femtologging.StreamHandler"),
    ]
    if args is not None:
        handler_entries.append(("args", args))
    if kwargs is not None:
        handler_entries.append(("kwargs", kwargs))
    return [
        ("loggers", [("keys", "root")]),
        ("handlers", [("keys", "h")]),
        ("handler_h", handler_entries),
        ("logger_root", [("handlers", "h")]),
    ]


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


def test_check_parameter_size_counts_code_points_not_bytes() -> None:
    """A non-ASCII value is measured in code points, not encoded bytes."""
    accepted = "é" * _MAX_HANDLER_PARAMETER_CHARS
    _check_parameter_size("h", "args", accepted)

    rejected = "é" * (_MAX_HANDLER_PARAMETER_CHARS + 1)
    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _check_parameter_size("h", "args", rejected)

    message = str(raised.value)
    assert str(len(rejected)) in message, "the diagnostic must report code points"
    assert rejected not in message, "the value must not be echoed"


@pytest.mark.parametrize("field", ["args", "kwargs"])
def test_check_parameter_size_accepts_exactly_the_limit(field: str) -> None:
    """A raw value at the limit is accepted."""
    _check_parameter_size("h", field, "x" * _MAX_HANDLER_PARAMETER_CHARS)


@pytest.mark.parametrize("field", ["args", "kwargs"])
def test_check_parameter_size_rejects_one_code_point_over_the_limit(
    field: str,
) -> None:
    """One code point over the limit raises without echoing the value."""
    # The sentinel occupies part of the budget so the total is exactly one
    # code point over the limit while remaining identifiable in the message.
    value = "MARKER" + "x" * (_MAX_HANDLER_PARAMETER_CHARS - len("MARKER") + 1)

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _check_parameter_size("h", field, value)

    message = str(raised.value)
    assert f"handler 'h' {field} has {len(value)} characters" in message, (
        "the diagnostic must name the handler, field and actual length"
    )
    assert f"the limit is {_MAX_HANDLER_PARAMETER_CHARS}" in message, (
        "the diagnostic must state the configured limit"
    )
    assert "MARKER" not in message, "the value must not be echoed"


def test_check_parameter_size_rejects_a_megabyte_without_echoing_it() -> None:
    """An approximately one-megabyte value is rejected without echo."""
    value = "MARKER" + "x" * (1024 * 1024)

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _check_parameter_size("h", "args", value)

    message = str(raised.value)
    assert str(len(value)) in message, "the diagnostic must state the actual length"
    assert "MARKER" not in message, "the value must not be echoed"


@pytest.mark.parametrize("field", ["args", "kwargs"])
def test_ini_to_dict_config_accepts_a_parameter_at_the_limit(field: str) -> None:
    """Translation accepts a raw parameter of exactly the allowed size."""
    value = "x" * _MAX_HANDLER_PARAMETER_CHARS
    sections = (
        _config_sections(args=value)
        if field == "args"
        else _config_sections(kwargs=value)
    )

    config = _ini_to_dict_config(sections, None, disable_existing=True)

    assert config["handlers"]["h"][field] == value, (
        "a value at the limit must survive translation unchanged"
    )


@pytest.mark.parametrize("field", ["args", "kwargs"])
def test_ini_to_dict_config_rejects_a_parameter_over_the_limit(field: str) -> None:
    """Translation rejects one code point more with a full diagnostic."""
    value = "x" * (_MAX_HANDLER_PARAMETER_CHARS + 1)
    sections = (
        _config_sections(args=value)
        if field == "args"
        else _config_sections(kwargs=value)
    )

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _ini_to_dict_config(sections, None, disable_existing=True)

    message = str(raised.value)
    assert f"handler 'h' {field} has {len(value)} characters" in message, (
        "the diagnostic must name the handler, field and actual length"
    )
    assert f"the limit is {_MAX_HANDLER_PARAMETER_CHARS}" in message, (
        "the diagnostic must state the configured limit"
    )
    assert value not in message, "the oversized value must not be echoed"


def test_ini_to_dict_config_rejects_an_oversized_megabyte_parameter() -> None:
    """A one-megabyte raw value is rejected with the usual diagnostic."""
    value = "MARKER" + "x" * (1024 * 1024)
    sections = _config_sections(args=value)

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _ini_to_dict_config(sections, None, disable_existing=True)

    message = str(raised.value)
    assert "handler 'h' args" in message, (
        "the diagnostic must name the handler and field"
    )
    assert str(len(value)) in message, "the diagnostic must state the actual length"
    assert "MARKER" not in message, "the value must not be echoed"


def test_ini_to_dict_config_checks_size_before_placeholder_names() -> None:
    """An oversized value with an unknown placeholder reports the size error."""
    value = "%(missing)s" + "x" * _MAX_HANDLER_PARAMETER_CHARS
    sections = _config_sections(kwargs=value)

    with pytest.raises(ValueError, match="characters; the limit is") as raised:
        _ini_to_dict_config(sections, None, disable_existing=True)

    assert "unknown placeholder" not in str(raised.value), (
        "the size error must take precedence over placeholder names"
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


def _handlers_config(
    handlers: dict[str, dict[str, str]],
    *,
    limit: int,
    monkeypatch: pytest.MonkeyPatch,
    handler_ids: cabc.Sequence[str] | None = None,
    ini_defaults: dict[str, str] | None = None,
    user_defaults: cabc.Mapping[str, object] | None = None,
) -> dict[str, typ.Any]:
    """Translate *handlers* with a patched cumulative expansion limit."""
    monkeypatch.setattr(
        "femtologging.file_config._MAX_EXPANDED_HANDLER_ARGS_CHARS", limit
    )
    ordered = list(handler_ids) if handler_ids is not None else list(handlers)
    sections: list[tuple[str, list[tuple[str, str]]]] = []
    if ini_defaults is not None:
        sections.append(("DEFAULT", list(ini_defaults.items())))
    sections.extend([
        ("loggers", [("keys", "root")]),
        ("handlers", [("keys", ", ".join(ordered))]),
        *(
            (f"handler_{hid}", list(entries.items()))
            for hid, entries in handlers.items()
        ),
        ("logger_root", [("handlers", ", ".join(ordered))]),
    ])
    return _ini_to_dict_config(sections, user_defaults, disable_existing=True)


_STREAM_HANDLER = "femtologging.StreamHandler"


def test_expansion_accepts_exactly_the_cumulative_limit(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A translation of exactly the budget is assembled and returned."""
    config = _handlers_config(
        {"h": {"class": _STREAM_HANDLER, "args": "[%(x)s%(x)s]"}},
        limit=8,
        monkeypatch=monkeypatch,
        ini_defaults={"x": "abc"},
    )

    assert config["handlers"]["h"]["args"] == "[abcabc]", (
        "one literal plus two replacements plus one literal must fit exactly"
    )


def test_expansion_rejects_one_code_point_over_the_cumulative_limit(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """One code point beyond the budget raises before assembly."""
    with pytest.raises(ValueError, match="cumulative limit is 8") as raised:
        _handlers_config(
            {"h": {"class": _STREAM_HANDLER, "args": "[%(x)s%(x)s]y"}},
            limit=8,
            monkeypatch=monkeypatch,
            ini_defaults={"x": "abc"},
        )

    message = str(raised.value)
    assert "handler 'h' args" in message, "the diagnostic must name handler and field"
    assert "9 characters" in message, "the diagnostic must state the attempted total"
    assert "abcabc" not in message, "the diagnostic must not echo expanded values"


def test_args_and_kwargs_share_the_cumulative_budget(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A later kwargs value sees the budget already spent by args."""
    with pytest.raises(ValueError, match="cumulative limit is 8") as raised:
        _handlers_config(
            {"h": {"class": _STREAM_HANDLER, "args": "abcde", "kwargs": "fghi"}},
            limit=8,
            monkeypatch=monkeypatch,
        )

    message = str(raised.value)
    assert "handler 'h' kwargs" in message, (
        "the error must name the field that crossed the budget"
    )
    assert "9 characters" in message, "both fields must count against one budget"


def test_two_handlers_share_the_cumulative_budget(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A later handler sees the budget already spent by an earlier one."""
    with pytest.raises(ValueError, match="cumulative limit is 8") as raised:
        _handlers_config(
            {
                "first": {"class": _STREAM_HANDLER, "args": "abcde"},
                "second": {"class": _STREAM_HANDLER, "args": "fghi"},
            },
            limit=8,
            monkeypatch=monkeypatch,
        )

    message = str(raised.value)
    assert "handler 'second' args" in message, (
        "the error must name the handler that crossed the budget"
    )
    assert "9 characters" in message, "every handler must share one budget"


def test_literal_only_fields_count_against_the_budget(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A field without placeholders still reserves its literal text."""
    accepted = _handlers_config(
        {"h": {"class": _STREAM_HANDLER, "args": "abcdefgh"}},
        limit=8,
        monkeypatch=monkeypatch,
    )
    assert accepted["handlers"]["h"]["args"] == "abcdefgh", (
        "a literal-only field at the budget must survive"
    )

    with pytest.raises(ValueError, match="cumulative limit is 8"):
        _handlers_config(
            {"h": {"class": _STREAM_HANDLER, "args": "abcdefghi"}},
            limit=8,
            monkeypatch=monkeypatch,
        )


def test_repeated_handler_id_is_counted_each_time(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Listing one handler ID twice expands it twice against the budget."""
    with pytest.raises(ValueError, match="cumulative limit is 8") as raised:
        _handlers_config(
            {"h": {"class": _STREAM_HANDLER, "args": "abcdefgh"}},
            limit=8,
            monkeypatch=monkeypatch,
            handler_ids=["h", "h"],
        )

    assert "16 characters" in str(raised.value), (
        "each occurrence of a repeated handler ID must reserve its own output"
    )


def test_non_ascii_expansion_counts_code_points(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """The budget counts code points, so eight accented letters fit in eight."""
    accepted = _handlers_config(
        {"h": {"class": _STREAM_HANDLER, "args": "é" * 8}},
        limit=8,
        monkeypatch=monkeypatch,
    )
    assert accepted["handlers"]["h"]["args"] == "é" * 8, (
        "eight code points must fit even though they encode to sixteen bytes"
    )

    with pytest.raises(ValueError, match="cumulative limit is 8"):
        _handlers_config(
            {"h": {"class": _STREAM_HANDLER, "args": "é" * 9}},
            limit=8,
            monkeypatch=monkeypatch,
        )


def test_large_default_referenced_many_times_is_rejected_before_assembly(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A 64 KiB default fills the budget exactly, and one more reference fails."""
    default = "MARKER" + "x" * (65_536 - len("MARKER"))
    accepted = _handlers_config(
        {"h": {"class": _STREAM_HANDLER, "args": "%(d)s" * 16}},
        limit=_MAX_EXPANDED_HANDLER_ARGS_CHARS,
        monkeypatch=monkeypatch,
        ini_defaults={"d": default},
    )
    assert len(accepted["handlers"]["h"]["args"]) == _MAX_EXPANDED_HANDLER_ARGS_CHARS, (
        "sixteen references to a 64 KiB default must fill the budget exactly"
    )

    def _fail_assembly(_parts: list[str]) -> str:
        """Fail if the expander assembles an oversized result."""
        msg = "assembly must not run for an oversized expansion"
        raise AssertionError(msg)

    monkeypatch.setattr(placeholders, "_assemble_parts", _fail_assembly)

    with pytest.raises(ValueError, match="cumulative limit") as raised:
        _handlers_config(
            {"h": {"class": _STREAM_HANDLER, "args": "%(d)s" * 17}},
            limit=_MAX_EXPANDED_HANDLER_ARGS_CHARS,
            monkeypatch=monkeypatch,
            ini_defaults={"d": default},
        )

    message = str(raised.value)
    assert str(17 * 65_536) in message, "the diagnostic must state the attempted total"
    assert default not in message, "the large default must not be echoed"


def test_kwargs_and_default_section_substitutions() -> None:
    """Kwargs expand from both the INI DEFAULT section and caller defaults."""
    sections: list[tuple[str, list[tuple[str, str]]]] = [
        ("DEFAULT", [("dir", "/var/log")]),
        ("loggers", [("keys", "root")]),
        ("handlers", [("keys", "h")]),
        (
            "handler_h",
            [
                ("class", _STREAM_HANDLER),
                ("kwargs", "{'path': '%(dir)s/app.log', 'tag': '%(tag)s'}"),
            ],
        ),
        ("logger_root", [("handlers", "h")]),
    ]

    config = _ini_to_dict_config(sections, {"tag": "svc"}, disable_existing=True)

    assert config["handlers"]["h"]["kwargs"] == (
        "{'path': '/var/log/app.log', 'tag': 'svc'}"
    ), "both default sources must reach ordinary kwargs substitutions"
