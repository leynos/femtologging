r"""Tests for the cumulative placeholder expansion budget.

One `_ExpansionBudget` of 1,048,576 code points spans every handler ``args``
and ``kwargs`` value in a `fileConfig` translation. These tests pin the exact
boundary, the shared scope across fields and handlers, the code-point unit,
and that an oversized expansion is rejected before the parts are joined or
passed to `dictConfig`.
"""

from __future__ import annotations

import dataclasses
import typing as typ

import pytest

import femtologging._placeholders as placeholders
from femtologging.file_config import (
    _MAX_EXPANDED_HANDLER_ARGS_CHARS,
    _ini_to_dict_config,
)

if typ.TYPE_CHECKING:
    import collections.abc as cabc

_STREAM_HANDLER = "femtologging.StreamHandler"


@dataclasses.dataclass(slots=True)
class _Translation:
    """One INI translation under a patched cumulative expansion limit."""

    handlers: dict[str, dict[str, str]]
    limit: int = _MAX_EXPANDED_HANDLER_ARGS_CHARS
    handler_ids: cabc.Sequence[str] | None = None
    ini_defaults: dict[str, str] | None = None
    user_defaults: cabc.Mapping[str, object] | None = None

    def translate(self, monkeypatch: pytest.MonkeyPatch) -> dict[str, typ.Any]:
        """Translate the handlers with the patched cumulative limit."""
        monkeypatch.setattr(
            "femtologging.file_config._MAX_EXPANDED_HANDLER_ARGS_CHARS", self.limit
        )
        ordered = (
            list(self.handler_ids)
            if self.handler_ids is not None
            else list(self.handlers)
        )
        sections: list[tuple[str, list[tuple[str, str]]]] = []
        if self.ini_defaults is not None:
            sections.append(("DEFAULT", list(self.ini_defaults.items())))
        sections.extend([
            ("loggers", [("keys", "root")]),
            ("handlers", [("keys", ", ".join(ordered))]),
            *(
                (f"handler_{hid}", list(entries.items()))
                for hid, entries in self.handlers.items()
            ),
            ("logger_root", [("handlers", ", ".join(ordered))]),
        ])
        return _ini_to_dict_config(sections, self.user_defaults, disable_existing=True)


def test_expansion_accepts_exactly_the_cumulative_limit(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A translation of exactly the budget is assembled and returned."""
    config = _Translation(
        {"h": {"class": _STREAM_HANDLER, "args": "[%(x)s%(x)s]"}},
        limit=8,
        ini_defaults={"x": "abc"},
    ).translate(monkeypatch)

    assert config["handlers"]["h"]["args"] == "[abcabc]", (
        "one literal plus two replacements plus one literal must fit exactly"
    )


def test_expansion_rejects_one_code_point_over_the_cumulative_limit(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """One code point beyond the budget raises before assembly."""
    with pytest.raises(ValueError, match="cumulative limit is 8") as raised:
        _Translation(
            {"h": {"class": _STREAM_HANDLER, "args": "[%(x)s%(x)s]y"}},
            limit=8,
            ini_defaults={"x": "abc"},
        ).translate(monkeypatch)

    message = str(raised.value)
    assert "handler 'h' args" in message, "the diagnostic must name handler and field"
    assert "9 characters" in message, "the diagnostic must state the attempted total"
    assert "abcabc" not in message, "the diagnostic must not echo expanded values"


def test_args_and_kwargs_share_the_cumulative_budget(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A later kwargs value sees the budget already spent by args."""
    with pytest.raises(ValueError, match="cumulative limit is 8") as raised:
        _Translation(
            {"h": {"class": _STREAM_HANDLER, "args": "abcde", "kwargs": "fghi"}},
            limit=8,
        ).translate(monkeypatch)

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
        _Translation(
            {
                "first": {"class": _STREAM_HANDLER, "args": "abcde"},
                "second": {"class": _STREAM_HANDLER, "args": "fghi"},
            },
            limit=8,
        ).translate(monkeypatch)

    message = str(raised.value)
    assert "handler 'second' args" in message, (
        "the error must name the handler that crossed the budget"
    )
    assert "9 characters" in message, "every handler must share one budget"


def test_literal_only_fields_count_against_the_budget(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A field without placeholders still reserves its literal text."""
    accepted = _Translation(
        {"h": {"class": _STREAM_HANDLER, "args": "abcdefgh"}},
        limit=8,
    ).translate(monkeypatch)
    assert accepted["handlers"]["h"]["args"] == "abcdefgh", (
        "a literal-only field at the budget must survive"
    )

    with pytest.raises(ValueError, match="cumulative limit is 8"):
        _Translation(
            {"h": {"class": _STREAM_HANDLER, "args": "abcdefghi"}},
            limit=8,
        ).translate(monkeypatch)


def test_repeated_handler_id_is_counted_each_time(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """Listing one handler ID twice expands it twice against the budget."""
    with pytest.raises(ValueError, match="cumulative limit is 8") as raised:
        _Translation(
            {"h": {"class": _STREAM_HANDLER, "args": "abcdefgh"}},
            limit=8,
            handler_ids=["h", "h"],
        ).translate(monkeypatch)

    assert "16 characters" in str(raised.value), (
        "each occurrence of a repeated handler ID must reserve its own output"
    )


def test_non_ascii_expansion_counts_code_points(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """The budget counts code points, so eight accented letters fit in eight."""
    accepted = _Translation(
        {"h": {"class": _STREAM_HANDLER, "args": "é" * 8}},
        limit=8,
    ).translate(monkeypatch)
    assert accepted["handlers"]["h"]["args"] == "é" * 8, (
        "eight code points must fit even though they encode to sixteen bytes"
    )

    with pytest.raises(ValueError, match="cumulative limit is 8"):
        _Translation(
            {"h": {"class": _STREAM_HANDLER, "args": "é" * 9}},
            limit=8,
        ).translate(monkeypatch)


def test_large_default_referenced_many_times_is_rejected_before_assembly(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A 64 KiB default fills the budget exactly, and one more reference fails."""
    default = "MARKER" + "x" * (65_536 - len("MARKER"))
    accepted = _Translation(
        {"h": {"class": _STREAM_HANDLER, "args": "%(d)s" * 16}},
        limit=_MAX_EXPANDED_HANDLER_ARGS_CHARS,
        ini_defaults={"d": default},
    ).translate(monkeypatch)
    assert len(accepted["handlers"]["h"]["args"]) == _MAX_EXPANDED_HANDLER_ARGS_CHARS, (
        "sixteen references to a 64 KiB default must fill the budget exactly"
    )

    def _fail_assembly(_parts: list[str]) -> str:
        """Fail if the expander assembles an oversized result."""
        msg = "assembly must not run for an oversized expansion"
        raise AssertionError(msg)

    monkeypatch.setattr(placeholders, "_assemble_parts", _fail_assembly)

    with pytest.raises(ValueError, match="cumulative limit") as raised:
        _Translation(
            {"h": {"class": _STREAM_HANDLER, "args": "%(d)s" * 17}},
            limit=_MAX_EXPANDED_HANDLER_ARGS_CHARS,
            ini_defaults={"d": default},
        ).translate(monkeypatch)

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
